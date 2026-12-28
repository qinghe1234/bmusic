use crate::bili::Track;
use anyhow::{Context, Result, bail, ensure};
use axum::{
    body::Body,
    http::{HeaderMap, StatusCode, header::*},
    response::{IntoResponse, Response},
};
use reqwest::{Client, Url};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::Mutex,
};
use tokio_util::io::ReaderStream;

pub struct Media {
    http: Client,
    root: PathBuf,
    limit: u64,
    locks: [Mutex<()>; 64],
    pruning: Mutex<()>,
}

fn start_range(raw: &str) -> Option<(u64, u64)> {
    let (span, size) = raw.strip_prefix("bytes ")?.split_once('/')?;
    let (a, b) = span.split_once('-')?;
    let (a, b, n) = (
        a.parse::<u64>().ok()?,
        b.parse::<u64>().ok()?,
        size.parse::<u64>().ok()?,
    );
    (a <= b && b.checked_add(1) == Some(n)).then_some((a, n))
}
fn parse_range(s: &str, len: u64) -> Option<(u64, u64)> {
    let (a, b) = s.strip_prefix("bytes=")?.split_once('-')?;
    let start = if a.is_empty() {
        len.saturating_sub(b.parse().ok()?)
    } else {
        a.parse().ok()?
    };
    let end = if a.is_empty() || b.is_empty() {
        len.checked_sub(1)?
    } else {
        b.parse::<u64>().ok()?.min(len.checked_sub(1)?)
    };
    (start <= end).then_some((start, end))
}

pub async fn local(mut file: fs::File, range: Option<&str>, mime: &str) -> Result<Response> {
    let len = file.metadata().await?.len();
    ensure!(len > 0, "空文件");
    let mut builder = Response::builder()
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes");
    let count = if let Some(r) = range {
        let Some((start, end)) = parse_range(r, len) else {
            return Ok((
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(CONTENT_RANGE, format!("bytes */{len}"))],
            )
                .into_response());
        };
        file.seek(std::io::SeekFrom::Start(start)).await?;
        builder = builder
            .status(206)
            .header(CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
        end - start + 1
    } else {
        len
    };
    Ok(builder
        .header(CONTENT_LENGTH, count)
        .body(Body::from_stream(ReaderStream::new(file.take(count))))?)
}

fn allowed(raw: &str, hosts: &[&str]) -> Result<Url> {
    let mut url = Url::parse(&if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_owned()
    })?;
    #[cfg(test)]
    if url.host_str() == Some("127.0.0.1") && url.scheme() == "http" {
        return Ok(url);
    }
    let host = url.host_str().unwrap_or_default();
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && hosts
                .iter()
                .any(|h| host == *h || host.ends_with(&format!(".{h}"))),
        "不支持的媒体地址"
    );
    url.set_scheme("https")
        .map_err(|_| anyhow::anyhow!("协议无效"))?;
    Ok(url)
}

/// 音轨 URL 仅来自 SDK，包括非标准端口。重定向也要检查，避免将内网响应转发给浏览器。
fn media_url(raw: &str) -> Result<Url> {
    let url = Url::parse(&if raw.starts_with("//") {
        format!("https:{raw}")
    } else {
        raw.to_owned()
    })?;
    #[cfg(test)]
    if url.host_str() == Some("127.0.0.1") && url.scheme() == "http" {
        return Ok(url);
    }
    let host = url.host_str().unwrap_or("");
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && [
                "bilivideo.com",
                "bilivideo.cn",
                "hdslb.com",
                "bilibili.com",
                "akamaized.net"
            ]
            .iter()
            .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
            && url.username().is_empty()
            && url.password().is_none(),
        "不支持的媒体地址"
    );
    Ok(url)
}

fn key(scope: &str, bvid: &str, cid: u64, track: &Track) -> String {
    crate::util::hex_lower(&Sha256::digest(format!(
        "{scope}/{bvid}/{cid}/{}/{}",
        track.id, track.codecs
    )))
}

impl Media {
    pub fn new(root: PathBuf, limit: u64) -> Result<Self> {
        let mut builder=Client::builder()
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36")
            .redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(25));
        if cfg!(test) {
            builder = builder.no_proxy();
        }
        Ok(Self {
            http: builder.build()?,
            root,
            limit,
            locks: std::array::from_fn(|_| Mutex::new(())),
            pruning: Mutex::new(()),
        })
    }

    pub async fn expand(&self, raw: &str) -> Result<String> {
        let url = allowed(raw, &["b23.tv", "bili2233.cn"])?;
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| e.without_url())?;
        let target = res
            .headers()
            .get(LOCATION)
            .context("短链无跳转地址")?
            .to_str()?;
        Ok(allowed(target, &["bilibili.com"])?.into())
    }

    pub async fn image(&self, raw: &str) -> Result<(&'static str, Vec<u8>)> {
        let url = allowed(
            raw,
            &[
                "hdslb.com",
                "biliimg.com",
                "gtimg.cn",
                "qpic.cn",
                "music.126.net",
                "mzstatic.com",
            ],
        )?;
        let mut req = self.http.get(url.clone()).timeout(Duration::from_secs(15));
        if url.host_str().unwrap_or("").ends_with("hdslb.com") {
            req = req.header(REFERER, "https://www.bilibili.com/")
        }
        let mut res = req
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.without_url())?;
        let mut data = Vec::new();
        while let Some(c) = res.chunk().await.map_err(|e| e.without_url())? {
            ensure!(data.len() + c.len() <= 8 * 1024 * 1024, "图片过大");
            data.extend_from_slice(&c);
        }
        let mime = if data.starts_with(&[255, 216, 255]) {
            "image/jpeg"
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else if data.starts_with(b"GIF8") {
            "image/gif"
        } else {
            bail!("封面格式无效")
        };
        Ok((mime, data))
    }

    async fn request(&self, url: &str, range: Option<&str>) -> Result<reqwest::Response> {
        let mut url = media_url(url)?;
        for _ in 0..6 {
            let mut req = self
                .http
                .get(url.clone())
                .header(REFERER, "https://www.bilibili.com/")
                .header(ACCEPT_ENCODING, "identity");
            if let Some(r) = range {
                req = req.header(RANGE, r)
            }
            let res = req.send().await.map_err(|e| e.without_url())?;
            if matches!(res.status().as_u16(), 301 | 302 | 303 | 307 | 308)
                && let Some(location) = res.headers().get(LOCATION).and_then(|v| v.to_str().ok())
            {
                let next = url
                    .join(location)
                    .map_err(|_| anyhow::anyhow!("音轨重定向地址无效"))?;
                url = media_url(next.as_str())?;
                continue;
            }
            return Ok(res);
        }
        bail!("音轨地址重定向次数过多")
    }

    pub async fn stream(
        &self,
        scope: &str,
        bvid: &str,
        cid: u64,
        track: &Track,
        headers: &HeaderMap,
    ) -> Result<Response> {
        let range = headers.get(RANGE).and_then(|v| v.to_str().ok());
        let full = self
            .root
            .join(format!("{}.bin", key(scope, bvid, cid, track)));
        if self.limit > 0
            && valid_cache(&full).await
            && let Ok(f) = fs::File::open(&full).await
        {
            return local(f, range, &track.mime).await;
        }
        for url in &track.urls {
            let Ok(res) = self.request(url, range).await else {
                continue;
            };
            if !matches!(res.status().as_u16(), 200 | 206 | 416) {
                continue;
            }
            let mut b = Response::builder()
                .status(res.status())
                .header(CONTENT_TYPE, &track.mime);
            for h in [CONTENT_RANGE, CONTENT_LENGTH, ACCEPT_RANGES] {
                if let Some(v) = res.headers().get(&h) {
                    b = b.header(h, v)
                }
            }
            let body = futures_util::stream::try_unfold(res, |mut r| async move {
                r.chunk()
                    .await
                    .map(|c| c.map(|bytes| (bytes, r)))
                    .map_err(|e| e.without_url())
            });
            return Ok(b.body(Body::from_stream(body))?);
        }
        bail!("暂时无法读取音轨")
    }

    async fn transfer(&self, url: &str, part: &Path, progress: &impl Fn(u64, u64)) -> Result<()> {
        let mut have = fs::metadata(part).await.map(|m| m.len()).unwrap_or(0);
        let mut res = self
            .request(url, (have > 0).then(|| format!("bytes={have}-")).as_deref())
            .await?;
        if have > 0
            && (res.status() == 416
                || res.status() == 206 && response_range(&res).is_none_or(|(a, _)| a != have))
        {
            res = self.request(url, None).await?;
            have = 0;
        }
        let total = match res.status().as_u16() {
            200 => {
                have = 0;
                res.content_length().context("音轨缺少长度")?
            }
            206 => {
                let (a, n) = response_range(&res).context("Content-Range 无效")?;
                ensure!(
                    a == have && res.content_length().is_none_or(|len| len == n - a),
                    "分段长度不一致"
                );
                n
            }
            s => bail!("音轨请求失败 HTTP {s}"),
        };
        ensure!(
            (1024..=16 * 1024 * 1024 * 1024u64).contains(&total),
            "音轨长度异常"
        );
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(have == 0)
            .append(have > 0)
            .open(part)
            .await?;
        progress(have, total);
        while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url())? {
            have += chunk.len() as u64;
            ensure!(have <= total, "音轨超出声明长度");
            file.write_all(&chunk).await?;
            progress(have, total);
        }
        file.flush().await?;
        ensure!(
            have == total && file.metadata().await?.len() == total,
            "音轨未下载完整"
        );
        Ok(())
    }

    // 临时输入由任务独占，硬链接让缓存淘汰不会打断转码。
    pub async fn download(
        &self,
        source: (&str, &str, u64),
        track: &Track,
        dest: &Path,
        progress: impl Fn(u64, u64),
    ) -> Result<bool> {
        let k = key(source.0, source.1, source.2, track);
        let guard = self.locks[stripe(&k)].lock().await;
        let full = self.root.join(format!("{k}.bin"));
        let part = if self.limit > 0 {
            fs::create_dir_all(&self.root).await?;
            if valid_cache(&full).await {
                link(&full, dest).await?;
                if let Ok(f) = std::fs::File::open(&full) {
                    let _ = f.set_modified(SystemTime::now());
                }
                return Ok(true);
            }
            self.root.join(format!("{k}.part"))
        } else {
            dest.to_owned()
        };
        let mut error = anyhow::anyhow!("没有可用下载地址");
        for url in track.urls.iter().take(4) {
            match self.transfer(url, &part, &progress).await {
                Err(e) => error = e,
                Ok(()) => {
                    if self.limit > 0 {
                        let len = fs::metadata(&part).await?.len();
                        fs::write(full.with_extension("len"), len.to_le_bytes()).await?;
                        fs::rename(&part, &full).await?;
                        link(&full, dest).await?;
                        drop(guard);
                        self.prune().await?;
                    }
                    return Ok(false);
                }
            }
        }
        Err(error)
    }

    async fn prune(&self) -> Result<()> {
        let Ok(_guard) = self.pruning.try_lock() else {
            return Ok(());
        };
        let mut entries = fs::read_dir(&self.root).await?;
        let mut files = Vec::new();
        let mut size = 0;
        while let Some(e) = entries.next_entry().await? {
            let p = e.path();
            if !matches!(p.extension().and_then(|v| v.to_str()), Some("bin" | "part")) {
                continue;
            }
            let k = p.file_stem().unwrap().to_string_lossy();
            if k.len() != 64 || !k.bytes().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            if let Ok(m) = e.metadata().await {
                size += m.len();
                files.push((m.modified()?, stripe(&k), m.len(), p));
            }
        }
        files.sort();
        for (ts, index, len, path) in files {
            if size <= self.limit {
                break;
            }
            if let Ok(_lock) = self.locks[index].try_lock()
                && fs::metadata(&path)
                    .await
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t == ts)
                && fs::remove_file(&path).await.is_ok()
            {
                if path.extension().is_some_and(|ext| ext == "bin") {
                    let _ = fs::remove_file(path.with_extension("len")).await;
                }
                size -= len
            }
        }
        Ok(())
    }
}
async fn valid_cache(path: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(path).await else {
        return false;
    };
    m.is_file()
        && m.len() >= 1024
        && fs::read(path.with_extension("len"))
            .await
            .is_ok_and(|data| data == m.len().to_le_bytes())
}
fn stripe(k: &str) -> usize {
    usize::from_str_radix(&k[..2], 16).unwrap() % 64
}
fn response_range(r: &reqwest::Response) -> Option<(u64, u64)> {
    start_range(r.headers().get(CONTENT_RANGE)?.to_str().ok()?)
}
async fn link(src: &Path, dest: &Path) -> Result<()> {
    if fs::hard_link(src, dest).await.is_err() {
        fs::copy(src, dest).await?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn resume_and_restart() {
        use axum::{Router, routing::get};
        let temp = tempfile::tempdir().unwrap();
        let part = temp.path().join("audio.part");
        let media = Media::new(temp.path().into(), 8192).unwrap();
        let app = Router::new()
            .route(
                "/resume",
                get(|headers: HeaderMap| async move {
                    assert_eq!(headers[RANGE], "bytes=1024-");
                    (
                        StatusCode::PARTIAL_CONTENT,
                        [(CONTENT_RANGE, "bytes 1024-2047/2048")],
                        vec![2u8; 1024],
                    )
                }),
            )
            .route(
                "/expired",
                get(|headers: HeaderMap| async move {
                    if headers.contains_key(RANGE) {
                        StatusCode::RANGE_NOT_SATISFIABLE.into_response()
                    } else {
                        vec![3u8; 2048].into_response()
                    }
                }),
            )
            .route(
                "/wrong",
                get(|| async {
                    (
                        StatusCode::PARTIAL_CONTENT,
                        [(CONTENT_RANGE, "bytes 0-2047/2048")],
                        vec![0u8; 1024],
                    )
                }),
            );
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
        fs::write(&part, vec![1u8; 1024]).await.unwrap();
        media
            .transfer(&format!("{base}/resume"), &part, &|_, _| {})
            .await
            .unwrap();
        assert_eq!(
            fs::read(&part).await.unwrap(),
            [vec![1; 1024], vec![2; 1024]].concat()
        );
        media
            .transfer(&format!("{base}/expired"), &part, &|_, _| {})
            .await
            .unwrap();
        assert_eq!(fs::read(&part).await.unwrap(), vec![3; 2048]);
        assert!(
            media
                .transfer(&format!("{base}/wrong"), &part, &|_, _| {})
                .await
                .is_err()
        );
        let full = temp.path().join(format!("{}.bin", "a".repeat(64)));
        fs::write(&full, vec![4; 2048]).await.unwrap();
        fs::write(full.with_extension("len"), 2048u64.to_le_bytes())
            .await
            .unwrap();
        assert!(valid_cache(&full).await);
        fs::write(&full, vec![4; 1200]).await.unwrap();
        assert!(!valid_cache(&full).await);
        Media::new(temp.path().into(), 1024)
            .unwrap()
            .prune()
            .await
            .unwrap();
        assert!(!full.exists() && !full.with_extension("len").exists());
    }
    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(parse_range("bytes=10-", 10), None);
        assert_eq!(parse_range("bytes=2-4", 10), Some((2, 4)));
        assert_eq!(start_range("bytes 2-9/10"), Some((2, 10)));
        assert_eq!(start_range("bytes 2-7/10"), None);
        assert!(allowed("https://i.hdslb.com.invalid/a", &["hdslb.com"]).is_err());
        assert!(allowed("http://localhost/a", &["hdslb.com"]).is_err());
    }
}
