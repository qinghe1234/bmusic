//! 每个视频任务只处理所选分 P，视频和音频分别下载后无重编码合并。
use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::PermissionsExt;

pub(super) async fn download(
    state: &AppState,
    task: &Task,
    progress: impl Fn(u64, u64),
    work: &Path,
) -> Result<Outcome> {
    let bili = state.bili();
    let (bv, part) = parse_target(&task.bvid, Some(task.part))?;
    let view = bili.view(&bv).await?;
    let cid = select_cid(&view, part)?;
    let page = view.pages.iter().find(|p| p.page == part);
    let title = if view.pages.len() > 1 {
        format!(
            "{} - P{} {}",
            view.title,
            part,
            page.map_or("", |p| p.part.as_str())
        )
    } else {
        view.title.clone()
    };
    let video = bili.video_track(&bv, cid, false).await?;
    let audio = bili.pick(&bv, cid, None).await?;
    let definition = video
        .height
        .map(|h| format!("{h}p"))
        .unwrap_or_else(|| format!("画质 {}", video.id));
    let quality = format!("{} · {}", definition, audio.quality());
    let out_dir = state.out_dir();
    let dir = out_dir.join("视频");
    prepare_output_dir(&out_dir, &dir).await?;
    let base = format!(
        "{} [{}-P{}].mp4",
        naming::safe_filename(&title, 50),
        bv.as_str(),
        part
    );
    let mut hash = DefaultHasher::new();
    dir.join(&base).hash(&mut hash);
    let _lock = state.outputs[hash.finish() as usize % state.outputs.len()]
        .lock()
        .await;
    let dest = unique_path(&dir, &base);
    let input = work.join("video.m4s");
    let sound = work.join("sound.m4s");
    let source = (bili.scope.as_str(), bv.as_str(), cid.get());
    update_task(state, &task.id, |t| {
        if !t.cancel.is_cancelled() {
            t.status = "准备视频音轨".into();
            t.title.clone_from(&title);
            t.quality.clone_from(&quality);
        }
    });
    state
        .media
        .download(source, &audio, &sound, |_, _| {})
        .await
        .context("获取视频音轨失败")?;
    state
        .media
        .download(source, &video, &input, progress)
        .await
        .context("获取视频画面失败")?;
    update_task(state, &task.id, |t| {
        if !t.cancel.is_cancelled() {
            t.stage = "convert".into();
            t.status = "合并视频".into();
            t.percent = 0.;
        }
    });
    let staged = tempfile::Builder::new()
        .prefix(".bmusic-")
        .suffix(".mp4")
        .tempfile_in(&dir)?;
    let duration = convert::probe_duration(&input).await;
    convert::mux_video(&input, &sound, staged.path(), |us| {
        if duration > 0. && us > 0 {
            update_task(state, &task.id, |t| {
                if t.stage == "convert" {
                    t.percent = t.percent.max((us as f64 / 10000. / duration).min(99.9));
                }
            });
        }
    })
    .await?;
    let size = staged.as_file().metadata()?.len();
    let file_name = dest
        .file_name()
        .context("无效的视频文件名")?
        .to_string_lossy()
        .into_owned();
    ensure!(!task.cancel.is_cancelled(), "已取消");
    staged
        .as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o644))?;
    staged.persist_noclobber(&dest)?;
    Ok(Outcome {
        duration: duration.round() as u64,
        path: dest,
        file_name,
        title: title.clone(),
        vid_title: title,
        artist: view.owner.name.clone(),
        up_name: view.owner.name.clone(),
        album: String::new(),
        quality,
        codec: format!("{} + {}", video.codecs, audio.codecs),
        lossless: audio.lossless(),
        has_cover: false,
        cover_file: String::new(),
        skipped: false,
        skip_reason: "",
        size,
    })
}
