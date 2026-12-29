use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use bpi_rs::{
    BpiClient,
    ids::{Bvid, Cid},
    search::{SearchOrder, SearchVideoParams},
    video::{VideoPlayUrlParams, VideoView, VideoViewParams, videostream_url::DashInfo},
};
use moka::future::Cache;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

pub(crate) fn client(cookie: &str) -> Result<BpiClient> {
    let mut builder = BpiClient::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(15));
    if !cookie.is_empty() {
        let cookie = cookie.trim();
        ensure!(
            !cookie.contains(['\r', '\n', ';']),
            "BILI_SESSDATA 只接受单个 Cookie 值"
        );
        if !cookie.is_empty() {
            builder = builder.cookie(format!("SESSDATA={cookie}"));
        }
    }
    Ok(builder.build()?)
}

fn clean_title(raw: &str) -> String {
    static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]+>").unwrap());
    MARKUP
        .replace_all(raw, "")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

pub fn duration(raw: &str) -> (String, u64) {
    // 接口也会返回超过 59 分钟的 mm:ss，例如 729:37。
    let seconds = raw.trim().split(':').try_fold(0_u64, |value, part| {
        value.checked_mul(60)?.checked_add(part.parse().ok()?)
    });
    let Some(seconds) = seconds else {
        return ("?".to_owned(), 0);
    };
    let text = if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    };
    (text, seconds)
}

// 每个客户端持有独立的缓存，服务端同一进程内的多个请求可复用结果。
pub struct Bili {
    client: BpiClient,
    views: Cache<Bvid, Arc<VideoView>>,
    streams: Cache<(Bvid, Cid), Vec<Track>>,
    http: reqwest::Client,
    cookie: String,
    pub scope: String,
}

impl Bili {
    pub fn new() -> Result<Self> {
        Self::with_cookie(&std::env::var("BILI_SESSDATA").unwrap_or_default())
    }

    pub fn with_cookie(cookie: &str) -> Result<Self> {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(cookie.trim().as_bytes());
        Ok(Self {
            client: client(cookie)?,
            http: reqwest::Client::builder()
                .user_agent(
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
                     (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
                )
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(15))
                .build()?,
            cookie: cookie.trim().to_owned(),
            scope: crate::util::hex_lower(&digest[..8]),
            views: Cache::builder()
                .max_capacity(64)
                .time_to_live(Duration::from_secs(3600))
                .build(),
            streams: Cache::builder()
                .max_capacity(128)
                .time_to_live(Duration::from_secs(90))
                .build(),
        })
    }

    /// 返回 (昵称, 是否有效大会员)。vip_status=1 表示会员状态正常，vip_type>0 表示有会员。
    pub async fn account_info(&self) -> Result<(String, bool)> {
        // bpi-rs 的 nav() 结构体没有会员字段，这里直接请求 nav 原始 JSON。
        let mut req = self
            .http
            .get("https://api.bilibili.com/x/web-interface/nav");
        if !self.cookie.is_empty() {
            req = req.header(reqwest::header::COOKIE, format!("SESSDATA={}", self.cookie));
        }
        let res = req
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.without_url())
            .context("无法验证登录状态")?;
        let value: Value = res
            .json()
            .await
            .map_err(|e| e.without_url())
            .context("无法验证登录状态")?;
        ensure!(
            value["code"].as_i64() == Some(0),
            "无法验证登录状态（{}）",
            value["message"].as_str().unwrap_or("接口错误")
        );
        let data = &value["data"];
        ensure!(
            data["isLogin"].as_bool() == Some(true),
            "SESSDATA 已过期或无效"
        );
        let uname = data["uname"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("已登录")
            .to_owned();
        let vip =
            data["vipStatus"].as_i64() == Some(1) && data["vipType"].as_i64().unwrap_or(0) > 0;
        Ok((uname, vip))
    }

    pub async fn search(&self, keyword: String, page: u32, limit: u8) -> Result<Value> {
        self.ordered_search(keyword, page, limit, "").await
    }

    pub async fn ordered_search(
        &self,
        keyword: String,
        page: u32,
        limit: u8,
        order: &str,
    ) -> Result<Value> {
        let order = match order {
            "click" => SearchOrder::Click,
            "pubdate" => SearchOrder::PubDate,
            "stow" => SearchOrder::Stow,
            "dm" => SearchOrder::Dm,
            _ => SearchOrder::TotalRank,
        };
        let params = SearchVideoParams::new(keyword)?
            .with_page(page)?
            .with_order(order);
        let result = self
            .client
            .search()
            .video(params)
            .await
            .context("B 站搜索失败")?;
        let items: Vec<_> = result
        .result
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.r#type == "video")
        .take(limit.into())
        .map(|item| {
            let (duration, duration_sec) = duration(&item.duration);
            let pic = if item.pic.starts_with("//") {
                format!("https:{}", item.pic)
            } else {
                item.pic
            };
            json!({
                "bvid": item.bvid, "aid": item.aid, "mid": item.mid, "author": item.author,
                "title": clean_title(&item.title), "duration": duration, "duration_sec": duration_sec,
                "pic": pic,
                "play": item.play, "pubdate": item.pubdate,
            })
        })
        .collect();
        Ok(json!({"page": result.page, "total": result.num_results, "items": items}))
    }
}

pub fn parse_target(input: &str, part: Option<u32>) -> Result<(Bvid, u32)> {
    let input = input.trim();
    let (id, page) = if input.starts_with("BV") {
        (input.to_owned(), None)
    } else {
        let url = reqwest::Url::parse(input).context("请输入 BV 号或完整视频链接")?;
        let host = url.host_str().unwrap_or_default();
        ensure!(
            matches!(url.scheme(), "https" | "http")
                && (host == "bilibili.com" || host.ends_with(".bilibili.com")),
            "仅支持 B 站视频链接"
        );
        let id = url
            .path_segments()
            .and_then(|mut parts| parts.find(|x| x.starts_with("BV")))
            .context("链接中缺少 BV 号")?
            .to_owned();
        let page = url
            .query_pairs()
            .find(|(k, _)| k == "p")
            .map(|(_, v)| v.into_owned());
        (id, page)
    };
    let page = match (part, page) {
        (Some(number), _) => number,
        (None, Some(value)) => value.parse::<u32>().context("链接分 P 编号无效")?,
        _ => 1,
    };
    ensure!(page > 0, "分 P 编号从 1 开始");
    Ok((id.parse()?, page))
}

pub fn select_cid(view: &VideoView, part: u32) -> Result<Cid> {
    if view.pages.is_empty() && part == 1 {
        return Ok(view.cid);
    }
    view.pages
        .iter()
        .find(|p| p.page == part)
        .map(|p| p.cid)
        .with_context(|| format!("该视频没有 P{part}"))
}

#[derive(Serialize, Clone)]
pub struct Track {
    pub id: u64,
    pub kind: &'static str,
    pub bandwidth: u64,
    pub codecs: String,
    pub mime: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    backup_count: usize,
    #[serde(skip)]
    pub urls: Vec<String>,
}

impl Track {
    pub fn source_format(&self) -> &'static str {
        match self.codecs.to_ascii_lowercase().as_str() {
            "flac" => "flac",
            s if s.starts_with("mp4a")
                || matches!(s, "ec-3" | "ac-3" | "eac3" | "ac3" | "aac" | "alac") =>
            {
                "m4a"
            }
            "opus" => "opus",
            _ => "flac",
        }
    }

    pub fn lossless(&self) -> bool {
        self.kind == "flac"
            || self.codecs.eq_ignore_ascii_case("flac")
            || self.codecs.eq_ignore_ascii_case("alac")
    }

    pub fn quality(&self) -> String {
        match self.kind {
            "flac" => "FLAC 无损".into(),
            "dolby" => format!("Dolby · {} kbps", self.bandwidth / 1000),
            _ => format!("{} kbps", self.bandwidth / 1000),
        }
    }
}

fn tracks(dash: DashInfo) -> Result<Vec<Track>> {
    let audio = dash.audio.into_iter().map(|s| ("audio", s));
    let flac = dash
        .flac
        .and_then(|f| f.audio)
        .into_iter()
        .map(|s| ("flac", s));
    let dolby = dash
        .dolby
        .and_then(|d| d.audio)
        .unwrap_or_default()
        .into_iter()
        .map(|s| ("dolby", s));
    let mut result: Vec<_> = audio
        .chain(flac)
        .chain(dolby)
        .chain(dash.video.into_iter().map(|s| ("video", s)))
        .filter(|(_, s)| {
            !s.base_url.trim().is_empty() || s.backup_url.iter().any(|v| !v.trim().is_empty())
        })
        .map(|(kind, s)| Track {
            id: s.id,
            kind,
            bandwidth: s.bandwidth,
            codecs: s.codecs,
            mime: s.mime_type,
            height: s.height,
            backup_count: s.backup_url.iter().filter(|v| !v.trim().is_empty()).count(),
            urls: std::iter::once(s.base_url)
                .chain(s.backup_url)
                .filter(|v| !v.trim().is_empty())
                .collect(),
        })
        .collect();
    ensure!(result.iter().any(|s| s.kind != "video"), "未找到可用音轨");
    result.sort_by_key(|s| std::cmp::Reverse((s.kind != "video", s.lossless(), s.bandwidth, s.id)));
    Ok(result)
}

async fn load_tracks(client: &BpiClient, bvid: Bvid, cid: Cid) -> Result<Vec<Track>> {
    // qn 指定视频清晰度，音质以本次会话实际返回的 DASH 音轨为准。
    let params = VideoPlayUrlParams::from_bvid(bvid, cid)
        .format_flags(4048)
        .format_version(0)
        .fourk(true)
        .quality(127)
        .high_quality(true);
    let data = client
        .video()
        .play_url(params)
        .await
        .context("B 站音轨查询失败")?;
    tracks(data.dash.context("该视频没有 DASH 数据")?)
}

impl Bili {
    pub async fn view(&self, bvid: &Bvid) -> Result<Arc<VideoView>> {
        self.views
            .try_get_with(bvid.clone(), async {
                self.client
                    .video()
                    .view(VideoViewParams::from_bvid(bvid.clone()))
                    .await
                    .map(Arc::new)
            })
            .await
            .context("获取视频信息失败")
    }

    async fn tracks(&self, bvid: Bvid, cid: Cid) -> Result<Vec<Track>> {
        self.streams
            .try_get_with((bvid.clone(), cid), load_tracks(&self.client, bvid, cid))
            .await
            .map_err(|e| anyhow::anyhow!("{e:#}"))
    }

    pub async fn pick(&self, bvid: &Bvid, cid: Cid, id: Option<u64>) -> Result<Track> {
        self.tracks(bvid.clone(), cid)
            .await?
            .into_iter()
            .find(|t| t.kind != "video" && id.is_none_or(|id| id == t.id))
            .context("音轨不可用")
    }

    pub async fn preview_audio(&self, bvid: &Bvid, cid: Cid) -> Result<Track> {
        let tracks = self.tracks(bvid.clone(), cid).await?;
        tracks
            .iter()
            .find(|t| t.kind == "audio" && t.codecs.starts_with("mp4a"))
            .or_else(|| tracks.iter().find(|t| t.kind != "video"))
            .cloned()
            .context("音轨不可用")
    }

    pub async fn video_track(&self, bvid: &Bvid, cid: Cid, preview: bool) -> Result<Track> {
        self.tracks(bvid.clone(), cid)
            .await?
            .into_iter()
            .filter(|t| t.kind == "video")
            .max_by_key(|t| {
                let avc = t.codecs.starts_with("avc");
                (
                    preview && avc,
                    preview && t.id <= 80,
                    t.id,
                    avc,
                    t.bandwidth,
                )
            })
            .context("当前账号没有可用的视频轨道")
    }

    #[cfg(test)]
    #[allow(dead_code)]
    pub async fn seed(&self, view: VideoView, dash: DashInfo) {
        self.streams
            .insert((view.bvid.clone(), view.cid), tracks(dash).unwrap())
            .await;
        self.views.insert(view.bvid.clone(), Arc::new(view)).await;
    }

    pub async fn videos(&self, targets: Vec<String>, part: Option<u32>) -> Result<Value> {
        let mut items = Vec::new();
        for input in targets {
            let (bvid, page) = parse_target(&input, part)?;
            let view = self.view(&bvid).await?;
            let cid = select_cid(&view, page)?;
            let key = (bvid.clone(), cid);
            let cached = self.streams.contains_key(&key);
            let audio: Vec<_> = self
                .tracks(bvid, cid)
                .await?
                .into_iter()
                .filter(|t| t.kind != "video")
                .collect();
            items.push(json!({
                "bvid": view.bvid, "title": view.title, "author": view.owner.name,
                "pages": view.pages, "part": page, "cid": cid,
                "tracks": audio, "tracks_cached": cached,
            }));
        }
        Ok(json!({"items": items}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_search_fields() {
        assert_eq!(duration("729:37"), ("12:09:37".to_owned(), 43777));
        assert_eq!(duration("3:9"), ("3:09".to_owned(), 189));
        assert_eq!(duration(""), ("?".to_owned(), 0));
        assert_eq!(clean_title("<em>Rust</em> &amp; Tokio"), "Rust & Tokio");
    }

    #[test]
    fn part_from_url_and_explicit_override() {
        let url = "https://www.bilibili.com/video/BV1bx411c7ux/?p=2";
        assert_eq!(parse_target(url, None).unwrap().1, 2);
        assert_eq!(parse_target(url, Some(1)).unwrap().1, 1);
        assert!(parse_target(&url.replace("p=2", "p=0"), None).is_err());
        assert!(parse_target(&url.replace("bilibili.com", "example.org"), None).is_err());
    }

    #[test]
    fn use_requested_page_not_position() {
        let view: VideoView = serde_json::from_value(json!({
            "bvid": "BV1bx411c7ux", "aid": 10, "cid": 20, "videos":2, "title":"样本", "pic":"",
            "owner":{"name":"甲","mid":1,"face":""},
            "stat":{"aid":10,"view":0,"danmaku":0,"reply":0,"coin":0,"share":0,"like":0},
            "pages":[{"cid":21,"page":2,"part":"乙","duration":60},
                     {"cid":20,"page":1,"part":"甲","duration":60}]
        }))
        .unwrap();
        assert_eq!(select_cid(&view, 2).unwrap().get(), 21);
        assert!(select_cid(&view, 3).is_err());
    }

    #[test]
    fn source_quality_is_not_inferred_from_bitrate_or_container() {
        let stream = |id, codec, rate| json!({"id":id,"codecs":codec,"baseUrl":"https://example.invalid/test","mimeType":"audio/mp4","bandwidth":rate});
        let mut raw = json!({"duration":5,"video":[],"audio":[stream(30216,"mp4a.40.2",64000),stream(30280,"mp4a.40.2",192000)]});
        let best = |d: &Value| {
            tracks(serde_json::from_value(d.clone()).unwrap())
                .unwrap()
                .remove(0)
        };
        assert_eq!(best(&raw).id, 30280);
        assert_eq!(best(&raw).source_format(), "m4a");
        raw["dolby"] = json!({"type":1,"audio":[stream(30250,"ec-3",900000)]});
        assert_eq!(best(&raw).kind, "dolby");
        assert!(!best(&raw).lossless());
        assert_eq!(best(&raw).source_format(), "m4a");
        raw["flac"] = json!({"audio":stream(30251,"fLaC",600000)});
        assert!(best(&raw).lossless());
        assert_eq!(best(&raw).source_format(), "flac");
    }

    #[test]
    fn parse_dash_without_exposing_urls() {
        let mut stream = json!({"id":30280,"baseUrl":"https://example.invalid/a",
            "backupUrl":null,"bandwidth":192000,"mimeType":"audio/mp4","codecs":"mp4a"});
        let mut raw = json!({"video":[],"duration":30,"audio":[stream],"flac":{"audio":null}});
        let regular = tracks(serde_json::from_value(raw.clone()).unwrap()).unwrap();
        assert_eq!(regular[0].backup_count, 0);
        stream["id"] = json!(30251);
        stream["codecs"] = json!("flac");
        stream["backupUrl"] = json!(["https://example.invalid/b", ""]);
        raw["flac"]["audio"] = stream;
        let parsed = tracks(serde_json::from_value(raw).unwrap()).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].kind, "flac");
        assert_eq!(parsed[0].backup_count, 1);
        assert!(
            !serde_json::to_string(&parsed)
                .unwrap()
                .contains("example.invalid")
        );
    }

    #[tokio::test]
    async fn same_key_coalesces_and_errors_are_not_cached() {
        let cache = Cache::new(2);
        let failed = cache.try_get_with(7, async { Err("offline") }).await;
        assert!(failed.is_err());
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let request = || {
            cache.try_get_with(7, async {
                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tokio::task::yield_now().await;
                Ok::<_, &str>(1)
            })
        };
        let (a, b) = tokio::join!(request(), request());
        assert_eq!(a.unwrap(), b.unwrap());
        assert_eq!(calls.into_inner(), 1);
    }
}
