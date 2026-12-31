//! ffmpeg / ffprobe 封装：转码、写标签与封面、探测时长和码率。
//! 参数与 Python 版 bmusic/convert.py 对齐。

use std::{
    collections::BTreeMap,
    ffi::OsString,
    io::Write as _,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
};

pub const FORMATS: [&str; 6] = ["mp3", "m4a", "flac", "wav", "aac", "opus"];

fn candidates() -> Vec<String> {
    let mut list = Vec::new();
    if let Ok(value) = std::env::var("FFMPEG")
        && !value.trim().is_empty()
    {
        list.push(value);
    }
    list.extend(
        [
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
            "/usr/bin/ffmpeg",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    list
}

fn which(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.to_string_lossy().into_owned())
}

pub fn ffmpeg_bin() -> Result<String> {
    for candidate in candidates() {
        let path = Path::new(&candidate);
        if path.is_file() {
            return Ok(candidate);
        }
    }
    which("ffmpeg").context("未找到 ffmpeg，请先安装：brew install ffmpeg")
}

fn ffprobe_bin() -> Option<String> {
    let ff = ffmpeg_bin().ok()?;
    if let Some(parent) = Path::new(&ff).parent() {
        let sibling = parent.join("ffprobe");
        if sibling.is_file() {
            return Some(sibling.to_string_lossy().into_owned());
        }
    }
    which("ffprobe")
}

fn arg(list: &mut Vec<OsString>, value: &str) {
    list.push(OsString::from(value));
}

async fn run(
    ff: &str,
    args: &[OsString],
    label: &str,
    secs: u64,
    progress: Option<&(dyn Fn(u64) + Sync)>,
) -> Result<()> {
    let mut command = Command::new(ff);
    if progress.is_some() {
        command.args(["-nostats", "-progress", "pipe:1"]);
    }
    let mut child = command
        .kill_on_drop(true)
        .arg("-nostdin")
        .args(args)
        .stdin(Stdio::null())
        .stdout(if progress.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("{label}: 无法启动 {ff}"))?;
    // 同时消费进度和 stderr，避免管道填满后阻塞子进程。取消和超时仍由 kill_on_drop 处理。
    let stdout = child.stdout.take();
    let read_progress = async move {
        if let (Some(stdout), Some(report)) = (stdout, progress) {
            let mut lines = BufReader::new(stdout).lines();
            while let Some(line) = lines.next_line().await? {
                if let Some(us) = line
                    .strip_prefix("out_time_us=")
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    report(us);
                }
            }
        }
        Ok::<(), std::io::Error>(())
    };
    let (output, ()) = tokio::time::timeout(Duration::from_secs(secs), async {
        tokio::try_join!(child.wait_with_output(), read_progress)
    })
    .await
    .with_context(|| format!("{label}: 执行超时"))?
    .with_context(|| format!("{label}: 无法读取 {ff} 输出"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        let text: String = text.trim().chars().take(500).collect();
        bail!("{label}: {text}");
    }
    Ok(())
}

pub struct AudioEncoding<'a> {
    pub bitrate: &'a str,
    pub copy_source: bool,
}

/// 把 DASH 音轨转成目标格式，可选写入封面和元数据。进度以微秒计。
pub async fn transcode(
    src: &Path,
    dst: &Path,
    fmt: &str,
    cover: Option<&[u8]>,
    meta: &[(String, String)],
    encoding: AudioEncoding<'_>,
    progress: impl Fn(u64) + Sync,
) -> Result<()> {
    let AudioEncoding {
        bitrate,
        copy_source,
    } = encoding;
    let fmt = fmt.to_ascii_lowercase();
    ensure!(FORMATS.contains(&fmt.as_str()), "不支持的格式: {fmt}");
    let ff = ffmpeg_bin()?;
    let mut cover_file = None;
    if let Some(bytes) = cover.filter(|_| matches!(fmt.as_str(), "mp3" | "m4a" | "flac")) {
        let mut file = tempfile::Builder::new().suffix(".jpg").tempfile()?;
        file.write_all(bytes)?;
        file.flush()?;
        cover_file = Some(file);
    }

    let mut a: Vec<OsString> = Vec::new();
    for value in [
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-i",
    ] {
        arg(&mut a, value);
    }
    a.push(src.as_os_str().to_owned());
    if let Some(file) = &cover_file {
        arg(&mut a, "-i");
        a.push(file.path().as_os_str().to_owned());
        for value in ["-map", "0:a:0", "-map", "1:v:0"] {
            arg(&mut a, value);
        }
    } else {
        for value in ["-map", "0:a:0"] {
            arg(&mut a, value);
        }
    }
    match fmt.as_str() {
        "mp3" => {
            for value in ["-c:a", "libmp3lame", "-b:a", bitrate] {
                arg(&mut a, value);
            }
            if cover_file.is_some() {
                for value in ["-c:v", "mjpeg", "-disposition:v", "attached_pic"] {
                    arg(&mut a, value);
                }
            }
            for value in ["-id3v2_version", "3", "-write_id3v1", "1"] {
                arg(&mut a, value);
            }
        }
        "m4a" => {
            let codec: &[&str] = if copy_source {
                &["-c:a", "copy", "-f", "mp4"]
            } else {
                &["-c:a", "aac", "-b:a", bitrate]
            };
            for &value in codec.iter().chain(&["-movflags", "+faststart"]) {
                arg(&mut a, value);
            }
            if cover_file.is_some() {
                for value in ["-c:v", "mjpeg", "-disposition:v", "attached_pic"] {
                    arg(&mut a, value);
                }
            }
        }
        "aac" => {
            for value in ["-c:a", "aac", "-b:a", bitrate, "-f", "adts"] {
                arg(&mut a, value);
            }
        }
        "flac" => {
            let codec: &[&str] = if copy_source {
                &["-c:a", "copy"]
            } else {
                &["-c:a", "flac", "-compression_level", "8"]
            };
            for &value in codec {
                arg(&mut a, value);
            }
            if cover_file.is_some() {
                for value in ["-c:v", "mjpeg", "-disposition:v", "attached_pic"] {
                    arg(&mut a, value);
                }
            }
        }
        "wav" => {
            for value in ["-c:a", "pcm_s16le"] {
                arg(&mut a, value);
            }
        }
        "opus" => {
            let codec: &[&str] = if copy_source {
                &["-c:a", "copy"]
            } else {
                &["-c:a", "libopus", "-b:a", "192k"]
            };
            for &value in codec {
                arg(&mut a, value);
            }
        }
        _ => bail!("不支持的格式: {fmt}"),
    }
    for (key, value) in meta {
        if !value.is_empty() {
            arg(&mut a, "-metadata");
            a.push(OsString::from(format!("{key}={value}")));
        }
    }
    a.push(dst.as_os_str().to_owned());
    run(&ff, &a, "ffmpeg 转码失败", 900, Some(&progress)).await?;
    let size = tokio::fs::metadata(dst).await.map(|m| m.len()).unwrap_or(0);
    ensure!(size >= 1024, "转码产物为空");
    Ok(())
}

async fn ffprobe(args: &[&str], secs: u64) -> Option<String> {
    let probe = ffprobe_bin()?;
    let output = tokio::time::timeout(
        Duration::from_secs(secs),
        Command::new(&probe)
            .kill_on_drop(true)
            .args(["-protocol_whitelist", "file,pipe"])
            .args(args)
            .stdin(Stdio::null())
            .output(),
    )
    .await
    .ok()?
    .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub async fn mux_video(
    video: &Path,
    audio: &Path,
    dst: &Path,
    progress: impl Fn(u64) + Sync,
) -> Result<()> {
    let ff = ffmpeg_bin()?;
    let mut args: Vec<OsString> = ["-y", "-hide_banner", "-loglevel", "error"]
        .into_iter()
        .map(Into::into)
        .collect();
    for path in [video, audio] {
        for s in ["-protocol_whitelist", "file,pipe", "-i"] {
            arg(&mut args, s)
        }
        args.push(path.as_os_str().to_owned());
    }
    for s in [
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-c",
        "copy",
        "-strict",
        "-2",
        "-movflags",
        "+faststart",
    ] {
        arg(&mut args, s)
    }
    args.push(dst.as_os_str().to_owned());
    run(&ff, &args, "合并视频失败", 1800, Some(&progress)).await?;
    ensure!(tokio::fs::metadata(dst).await?.len() > 1024, "视频文件为空");
    Ok(())
}

pub async fn probe_duration(path: &Path) -> f64 {
    let text = path.to_string_lossy().into_owned();
    let out = ffprobe(
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
            &text,
        ],
        30,
    )
    .await;
    out.and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0)
}

pub async fn probe_bitrate(path: &Path) -> u64 {
    let text = path.to_string_lossy().into_owned();
    let out = ffprobe(
        &[
            "-v",
            "error",
            "-show_entries",
            "format=bit_rate",
            "-of",
            "default=nw=1:nk=1",
            &text,
        ],
        20,
    )
    .await;
    out.and_then(|v| {
        v.lines()
            .next()
            .and_then(|line| line.trim().parse::<f64>().ok())
    })
    .unwrap_or(0.0)
    .max(0.0) as u64
}

/// 读现有标签（小写 key），失败返回空表。
pub async fn read_meta(path: &Path) -> BTreeMap<String, String> {
    let text = path.to_string_lossy().into_owned();
    let mut map = BTreeMap::new();
    let Some(out) = ffprobe(
        &[
            "-v",
            "error",
            "-show_entries",
            "format_tags",
            "-of",
            "json",
            &text,
        ],
        30,
    )
    .await
    else {
        return map;
    };
    let Ok(data) = serde_json::from_str::<Value>(&out) else {
        return map;
    };
    if let Some(tags) = data.pointer("/format/tags").and_then(Value::as_object) {
        for (key, value) in tags {
            let value = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            map.insert(key.to_ascii_lowercase(), value);
        }
    }
    map
}

pub async fn has_cover(path: &Path) -> bool {
    let text = path.to_string_lossy().into_owned();
    ffprobe(
        &[
            "-v",
            "error",
            "-select_streams",
            "v",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "csv=p=0",
            &text,
        ],
        30,
    )
    .await
    .is_some_and(|out| !out.trim().is_empty())
}

/// 把已嵌入的封面抽成 bytes；太小或不存在返回 None。
pub async fn extract_cover(path: &Path) -> Option<Vec<u8>> {
    let ff = ffmpeg_bin().ok()?;
    let tmp = tempfile::Builder::new().suffix(".jpg").tempfile().ok()?;
    let tmp_path = tmp.path().to_owned();
    let mut a: Vec<OsString> = Vec::new();
    for value in ["-y", "-hide_banner", "-loglevel", "error", "-i"] {
        arg(&mut a, value);
    }
    a.push(path.as_os_str().to_owned());
    for value in ["-map", "0:v:0", "-frames:v", "1", "-f", "image2"] {
        arg(&mut a, value);
    }
    a.push(tmp_path.as_os_str().to_owned());
    if run(&ff, &a, "抽封面失败", 60, None).await.is_err() {
        return None;
    }
    let data = tokio::fs::read(&tmp_path).await.ok()?;
    (data.len() > 512).then_some(data)
}

pub async fn write_cover_file(cover: &[u8], directory: &Path) -> Result<PathBuf> {
    let meta = tokio::fs::symlink_metadata(directory)
        .await
        .context("封面目录不存在")?;
    ensure!(
        meta.file_type().is_dir() && !meta.file_type().is_symlink(),
        "封面目录不能是符号链接"
    );
    let path = directory.join("cover.jpg");
    if let Ok(existing) = tokio::fs::symlink_metadata(&path).await {
        ensure!(
            existing.file_type().is_file() && !existing.file_type().is_symlink(),
            "封面文件不能是符号链接"
        );
    }
    let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
    tmp.write_all(cover)?;
    tmp.as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o644))?;
    tmp.persist(&path)?;
    Ok(path)
}

/// 只改标签/封面，音频流原样复制；cover 为 None 时保留原封面。
pub async fn retag(src: &Path, meta: &[(String, String)], cover: Option<&[u8]>) -> Result<()> {
    let ff = ffmpeg_bin()?;
    let ext = src
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_else(|| ".mp3".to_owned());
    let staged = tempfile::Builder::new()
        .suffix(&ext)
        .tempfile_in(src.parent().context("无效路径")?)?;
    let out = staged.path().to_owned();

    let mut cover_file = None;
    if let Some(bytes) = cover.filter(|_| matches!(ext.as_str(), ".m4a" | ".mp3" | ".flac")) {
        let mut file = tempfile::Builder::new().suffix(".jpg").tempfile()?;
        file.write_all(bytes)?;
        file.flush()?;
        cover_file = Some(file);
    }

    let mut a: Vec<OsString> = Vec::new();
    for value in [
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file,pipe",
        "-i",
    ] {
        arg(&mut a, value);
    }
    a.push(src.as_os_str().to_owned());
    if let Some(file) = &cover_file {
        arg(&mut a, "-i");
        a.push(file.path().as_os_str().to_owned());
        for value in [
            "-map",
            "0:a",
            "-map",
            "1:v",
            "-c",
            "copy",
            "-c:v",
            "mjpeg",
            "-disposition:v",
            "attached_pic",
        ] {
            arg(&mut a, value);
        }
    } else {
        for value in ["-map", "0", "-c", "copy"] {
            arg(&mut a, value);
        }
    }
    if matches!(ext.as_str(), ".m4a" | ".mp4" | ".aac") {
        for value in ["-movflags", "+faststart"] {
            arg(&mut a, value);
        }
    }
    if ext == ".mp3" {
        for value in ["-id3v2_version", "3", "-write_id3v1", "1"] {
            arg(&mut a, value);
        }
    }
    for (key, value) in meta {
        if !value.is_empty() {
            arg(&mut a, "-metadata");
            a.push(OsString::from(format!("{key}={value}")));
        }
    }
    a.push(out.as_os_str().to_owned());

    let result = run(&ff, &a, "改写标签失败", 300, None).await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&out).await;
        return result;
    }
    let size = tokio::fs::metadata(&out)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if size < 1024 {
        let _ = tokio::fs::remove_file(&out).await;
        bail!("改写标签产物为空");
    }
    std::fs::set_permissions(&out, std::fs::metadata(src)?.permissions())?;
    staged.persist(src)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preserve_flac_and_dolby_audio_without_reencoding() {
        let Ok(ff) = ffmpeg_bin() else { return };
        let temp = tempfile::tempdir().unwrap();
        for (codec, format) in [("flac", "flac"), ("eac3", "m4a")] {
            let input = temp.path().join(format!("input-{codec}.mp4"));
            let output = temp.path().join(format!("saved.{format}"));
            assert!(
                Command::new(&ff)
                    .args([
                        "-nostdin",
                        "-loglevel",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "anullsrc=r=48000:cl=stereo",
                        "-t",
                        "4",
                        "-c:a",
                        codec,
                        "-strict",
                        "-2"
                    ])
                    .arg(&input)
                    .status()
                    .await
                    .unwrap()
                    .success()
            );
            transcode(
                &input,
                &output,
                format,
                None,
                &[],
                AudioEncoding {
                    bitrate: "320k",
                    copy_source: true,
                },
                |_| {},
            )
            .await
            .unwrap();
            let encoded = |path: PathBuf| {
                let ff = ff.clone();
                async move {
                    let r = Command::new(ff)
                        .args(["-nostdin", "-loglevel", "error", "-i"])
                        .arg(path)
                        .args(["-map", "0:a:0", "-c:a", "copy", "-f", "data", "pipe:1"])
                        .output()
                        .await
                        .unwrap();
                    assert!(r.status.success() && !r.stdout.is_empty());
                    r.stdout
                }
            };
            assert!(
                encoded(input).await == encoded(output).await,
                "{codec} 音频数据发生改变"
            );
        }
    }

    #[tokio::test]
    async fn probes_on_missing_file_are_soft() {
        let missing = std::path::Path::new("/nonexistent/bmusic-probe-test.mp3");
        assert_eq!(probe_duration(missing).await, 0.0);
        assert_eq!(probe_bitrate(missing).await, 0);
        assert!(read_meta(missing).await.is_empty());
        assert!(!has_cover(missing).await);
    }

    #[tokio::test]
    async fn cover_file_gets_shared_read_permission_and_rejects_symlink_dir() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_cover_file(b"jpeg-bytes", dir.path()).await.unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644
        );
        let target = tempfile::tempdir().unwrap();
        let link = target.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert!(write_cover_file(b"x", &link).await.is_err());
    }
}
