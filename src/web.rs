//! HTTP 服务，内嵌音乐搜索和下载管理页面，兼容 Python 版 server.py 的接口。

use std::{collections::HashMap, convert::Infallible, net::SocketAddr, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Query as AxumQuery, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::{
        Html, IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post},
};
use bpi_rs::ids::{Bvid, Cid};
use regex::Regex;
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::broadcast,
    time::{Duration as TimeSpan, Instant},
};

use crate::{
    bili::{self, select_cid},
    config, convert, lookup, naming,
    ranking::Query,
    task_store::TaskEvent,
    tasks::{self, AppState, DownloadReq},
    util::{human_duration, percent_encode, to_sec},
};

const MUSIC_HTML: &str = include_str!("../web/music.html");
#[cfg(test)]
#[path = "workflow_tests.rs"]
mod workflow_tests;

fn err(status: StatusCode, message: impl ToString) -> Response {
    (status, Json(json!({"error": message.to_string()}))).into_response()
}

pub async fn serve(address: SocketAddr) -> Result<()> {
    let state = AppState::new_with_out(None)?.start_web(&config::task_db_path())?;
    #[cfg(unix)]
    if let Some(path) = gateway_socket_path() {
        return serve_gateway(state, path).await;
    }
    if !address.ip().is_loopback() {
        eprintln!("警告：独立模式监听 {address}，请确保前面有带认证的反向代理保护");
    }
    let socket = TcpListener::bind(address)
        .await
        .with_context(|| format!("无法监听 {address}"))?;
    let stop = state.shutdown.clone();
    let app = router(state);
    println!("bmusic Rust Web  http://{}/", socket.local_addr()?);
    axum::serve(socket, app)
        .with_graceful_shutdown(async move {
            shutdown().await;
            stop.cancel();
        })
        .await?;
    Ok(())
}

#[cfg(unix)]
fn gateway_socket_path() -> Option<std::path::PathBuf> {
    std::env::var("BMUSIC_GATEWAY_SOCKET")
        .ok()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
}

#[cfg(unix)]
async fn serve_gateway(state: Arc<AppState>, path: std::path::PathBuf) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("无法创建网关套接字目录 {}", dir.display()))?;
    }
    if path.symlink_metadata().is_ok() {
        std::fs::remove_file(&path)
            .with_context(|| format!("无法清理旧网关套接字 {}", path.display()))?;
    }
    let listener = tokio::net::UnixListener::bind(&path)
        .with_context(|| format!("无法监听 fnOS 网关套接字 {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        .with_context(|| format!("无法设置网关套接字权限 {}", path.display()))?;
    let base = router(state.clone());
    let app = Router::new()
        .route("/app/bmusic/", get(index_gateway))
        .nest("/app/bmusic", base.clone())
        .fallback_service(base)
        .layer(axum::middleware::from_fn(require_gateway_admin));
    println!("fnOS 网关套接字（仅统一网关访问） {}", path.display());
    let stop = state.shutdown.clone();
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown().await;
            stop.cancel();
        })
        .await;
    let _ = std::fs::remove_file(&path);
    result.context("fnOS 网关监听异常")?;
    Ok(())
}

/// fnOS 统一网关会在转发前写入登录用户信息。只信任网关注入的
/// X-Trim-Userid / X-Trim-Isadmin，并要求管理员；健康检查豁免。
async fn require_gateway_admin(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path();
    if matches!(
        path,
        "/healthz" | "/healthz/" | "/app/bmusic/healthz" | "/app/bmusic/healthz/"
    ) {
        return next.run(req).await;
    }
    let headers = req.headers();
    let uid = headers
        .get("x-trim-userid")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .unwrap_or("");
    if uid.is_empty() || !uid.bytes().all(|b| b.is_ascii_digit()) {
        return err(StatusCode::UNAUTHORIZED, "需要飞牛账号登录");
    }
    let is_admin = headers
        .get("x-trim-isadmin")
        .and_then(|v| v.to_str().ok())
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
        .unwrap_or(false);
    if !is_admin {
        return err(StatusCode::FORBIDDEN, "仅管理员可以使用此应用");
    }
    next.run(req).await
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => (),
                _ = term.recv() => (),
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
        .route("/assets/{file}", get(asset))
        .route("/healthz", get(health))
        .route("/api/search", get(api_search))
        .route("/api/resolve", get(api_resolve))
        .route("/api/pages", get(api_pages))
        .route("/api/preview", get(api_preview))
        .route("/api/stream", get(api_stream))
        .route("/api/img", get(api_img))
        .route("/api/tasks", get(api_tasks))
        .route("/api/tasks/events", get(task_events))
        .route("/api/file", get(api_file))
        .route("/api/lookup", get(api_lookup))
        .route("/api/guess", get(api_guess))
        .route("/api/cover", get(api_cover))
        .route("/api/config", get(api_config))
        .route("/api/fs", get(api_fs))
        .route("/api/outdir", post(api_outdir))
        .route("/api/login", post(api_login))
        .route("/api/login/qr", post(qr_login::handle))
        .layer(axum::Extension(qr_login::sessions()))
        .route("/api/download", post(api_download))
        .route("/api/retag", post(api_retag))
        .route("/api/autorename", post(api_autorename))
        .route("/api/reveal", post(api_reveal))
        .route("/api/open-dir", post(api_open_dir))
        .route("/api/clear", post(api_clear))
        .route("/api/clear-failed", post(api_clear_failed))
        .route("/api/task", post(api_task))
        .layer(axum::middleware::from_fn(same_origin))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .fallback(not_found)
        .with_state(state)
}

async fn same_origin(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let headers = req.headers();
    if headers
        .get("sec-fetch-site")
        .is_some_and(|s| !matches!(s.to_str(), Ok("same-origin" | "none")))
        || (req.method() == axum::http::Method::POST
            && headers.get(header::ORIGIN).is_some_and(|origin| {
                !origin
                    .to_str()
                    .ok()
                    .and_then(|s| s.split_once("://"))
                    .is_some_and(|(proto, host)| {
                        matches!(proto, "https" | "http")
                            && headers
                                .get(header::HOST)
                                .and_then(|h| h.to_str().ok())
                                .is_some_and(|h| authority_host(h) == authority_host(host))
                    })
            }))
    {
        return err(StatusCode::FORBIDDEN, "不允许跨站请求");
    }
    next.run(req).await
}

/// 比较主机名时忽略端口。fnOS 统一网关用 nginx `Host $host` 转发，
/// 会去掉浏览器 Origin 里的 5666 等端口；浏览器页面与请求仍是同源。
fn authority_host(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else {
        authority.split(':').next().unwrap_or(authority)
    }
}

async fn not_found() -> Response {
    err(StatusCode::NOT_FOUND, "接口不存在")
}

// 只提供编译时内嵌的页面资源，独立部署无需额外的静态文件目录。
async fn asset(axum::extract::Path(file): axum::extract::Path<String>) -> Response {
    let (mime, bytes): (&str, &'static [u8]) = match file.as_str() {
        "studio.css" => (
            "text/css; charset=utf-8",
            include_bytes!("../web/studio.css"),
        ),
        "studio.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/studio.js"),
        ),
        "mark.svg" => ("image/svg+xml", include_bytes!("../web/mark.svg")),
        "dusk.webp" => ("image/webp", include_bytes!("../web/dusk.webp")),
        "genres.webp" => ("image/webp", include_bytes!("../web/genres.webp")),
        _ => return not_found().await,
    };
    (
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CACHE_CONTROL,
                if mime == "image/webp" {
                    "public, max-age=86400"
                } else {
                    "no-cache"
                },
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

async fn index() -> impl IntoResponse {
    index_with(MUSIC_HTML.to_owned())
}

async fn index_gateway() -> impl IntoResponse {
    index_with(
        MUSIC_HTML
            .replace("href=\"assets/", "href=\"/app/bmusic/assets/")
            .replace("src=\"assets/", "src=\"/app/bmusic/assets/"),
    )
}

fn index_with(html: String) -> impl IntoResponse {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'; img-src 'self' data:; base-uri 'none'; frame-ancestors 'self'; form-action 'self'",
            ),
        ],
        Html(html),
    )
}

async fn health() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

// ------------------------------------------------------------------ 工具

fn pic_url(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("//") {
        format!("https:{rest}")
    } else {
        raw.to_owned()
    }
}

fn fmt_duration(secs: u64) -> (String, u64) {
    (human_duration(secs), secs)
}

fn qparam<'a>(q: &'a HashMap<String, String>, key: &str) -> &'a str {
    q.get(key).map(String::as_str).unwrap_or("")
}

async fn check_login(state: &AppState) -> Value {
    if config::configured_sessdata(&state.store).is_empty() {
        return json!({"logged_in": false, "uname": null, "vip": false});
    }
    match state.bili().account_info().await {
        Ok((uname, vip)) => json!({"logged_in": true, "uname": uname, "vip": vip}),
        Err(e) => {
            json!({"logged_in": false, "uname": null, "vip": false, "error": format!("{e:#}")})
        }
    }
}

pub(crate) async fn extract_bvid(
    state: &AppState,
    text: &str,
) -> std::result::Result<(String, Option<u32>), String> {
    let bv_re = Regex::new(r"BV[0-9A-Za-z]{10}").unwrap();
    let url_re = Regex::new(r"https?://[^\s]+").unwrap();
    let page_re = Regex::new(r"[?&]p=(\d+)").unwrap();
    let find_page = |s: &str| {
        page_re
            .captures(s)
            .and_then(|c| c.get(1))
            .and_then(|m| m.as_str().parse::<u32>().ok())
    };
    let mut source = text.to_owned();
    let mut page = find_page(&source);
    if !bv_re.is_match(&source)
        && let Some(m) = url_re.find(&source)
    {
        let url = m
            .as_str()
            .trim_end_matches(|c: char| ")，。；、！？.,;!\"'".contains(c));
        let host = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        if host == "b23.tv"
            || host.ends_with(".b23.tv")
            || host == "bili2233.cn"
            || host.ends_with(".bili2233.cn")
        {
            let target = state
                .media
                .expand(url)
                .await
                .map_err(|e| format!("短链接解析失败：{e:#}"))?;
            page = find_page(&target).or(page);
            source = target;
        }
    }
    if let Some(m) = bv_re.find(&source) {
        return Ok((m.as_str().to_owned(), page));
    }
    Err("无法从输入中识别 bvid，请贴完整视频链接或 BV 号".into())
}

// ------------------------------------------------------------------ 解析 / 搜索

async fn api_search(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let keyword = qparam(&q, "q").trim().to_owned();
    if keyword.is_empty() {
        return err(StatusCode::BAD_REQUEST, "请输入搜索关键词");
    }
    let order = qparam(&q, "order").trim().to_owned();
    let page = qparam(&q, "page")
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|p| *p >= 1)
        .unwrap_or(1);
    match state.bili().ordered_search(keyword, page, 20, &order).await {
        Ok(value) => Json(value).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn view_json(
    state: &AppState,
    text: &str,
    with_page: bool,
) -> std::result::Result<Value, String> {
    let (bvid, page) = extract_bvid(state, text).await?;
    let bv: Bvid = bvid.parse().map_err(|e| format!("BV 号无效：{e}"))?;
    let view = state.bili().view(&bv).await.map_err(|e| format!("{e:#}"))?;
    if let Some(p) = page {
        if p == 0 {
            return Err("分 P 编号从 1 开始".into());
        }
        if !view.pages.is_empty() && !view.pages.iter().any(|x| x.page == p) {
            return Err(format!("该视频没有 P{p}"));
        }
    }
    let total: u64 = view.pages.iter().map(|p| p.duration).sum();
    let (duration, _) = fmt_duration(total);
    let mut obj = json!({
        "bvid": view.bvid.as_str(),
        "title": view.title,
        "author": view.owner.name,
        "pic": pic_url(&view.pic),
        "pages": view.pages,
        "cid": view.cid.get(),
    });
    if with_page {
        let (d, _) = bili::duration(&duration);
        obj["duration"] = json!(d);
        if let Some(p) = page {
            obj["page"] = json!(p);
        }
    }
    Ok(obj)
}

async fn api_resolve(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let input = qparam(&q, "url").trim().to_owned();
    if input.is_empty() {
        return err(StatusCode::BAD_REQUEST, "缺少链接");
    }
    match view_json(&state, &input, true).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}

async fn api_pages(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let bvid = qparam(&q, "bvid").trim().to_owned();
    if bvid.is_empty() {
        return err(StatusCode::BAD_REQUEST, "缺少 bvid");
    }
    match view_json(&state, &bvid, false).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}

// ------------------------------------------------------------------ 试听

async fn api_preview(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let bvid = qparam(&q, "bvid").trim().to_owned();
    let part = qparam(&q, "part").trim().parse::<u32>().unwrap_or(1);
    let qid = qparam(&q, "q").trim().parse::<u64>().ok();
    let bv: Bvid = match bvid.parse() {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("BV 号无效：{e}")),
    };
    let bili = state.bili();
    let view = match bili.view(&bv).await {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    };
    let cid = match select_cid(&view, part) {
        Ok(c) => c,
        Err(e) => return err(StatusCode::BAD_REQUEST, format!("{e:#}")),
    };
    let audio = match qid {
        Some(id) => bili.pick(&bv, cid, Some(id)).await,
        None => bili.preview_audio(&bv, cid).await,
    };
    let track = match audio {
        Ok(t) => t,
        Err(e) => return err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    };
    let video_src = bili
        .video_track(&bv, cid, true)
        .await
        .ok()
        .map(|_| format!("/api/stream?bvid={}&cid={}&kind=video", bvid, cid.get()));
    let secs = view
        .pages
        .iter()
        .find(|p| p.page == part)
        .map(|p| p.duration)
        .unwrap_or_else(|| view.pages.iter().map(|p| p.duration).sum());
    let title = if view.pages.len() > 1 {
        match view.pages.iter().find(|p| p.page == part) {
            Some(pg) if !pg.part.trim().is_empty() => {
                format!("{} - P{} {}", view.title, part, pg.part.trim())
            }
            _ => view.title.clone(),
        }
    } else {
        view.title.clone()
    };
    Json(json!({
        "bvid": bvid,
        "cid": cid.get(),
        "title": title,
        "author": view.owner.name,
        "pic": pic_url(&view.pic),
        "duration": secs,
        "quality": track.quality(),
        "codecs": track.codecs,
        "video_src": video_src,
        "src": format!("/api/stream?bvid={}&cid={}&q={}", bvid, cid.get(), track.id),
    }))
    .into_response()
}

async fn api_stream(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let bvid = qparam(&q, "bvid").trim().to_owned();
    let Ok(bv) = bvid.parse::<Bvid>() else {
        return err(StatusCode::BAD_REQUEST, "BV 号无效");
    };
    let Ok(cid_num) = qparam(&q, "cid").trim().parse::<u64>() else {
        return err(StatusCode::BAD_REQUEST, "cid 无效");
    };
    let Ok(cid) = Cid::new(cid_num) else {
        return err(StatusCode::BAD_REQUEST, "cid 无效");
    };
    let qid = qparam(&q, "q").trim().parse::<u64>().ok();
    let bili = state.bili();
    match bili.view(&bv).await {
        Ok(view) if view.cid == cid || view.pages.iter().any(|p| p.cid == cid) => (),
        Ok(_) => return err(StatusCode::BAD_REQUEST, "分 P 不属于此视频"),
        Err(e) => return err(StatusCode::BAD_GATEWAY, e),
    }
    let selected = if qparam(&q, "kind") == "video" {
        bili.video_track(&bv, cid, true).await
    } else {
        bili.pick(&bv, cid, qid).await
    };
    let track = match selected {
        Ok(t) => t,
        Err(e) => return err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    };
    match state
        .media
        .stream(&bili.scope, bv.as_str(), cid.get(), &track, &headers)
        .await
    {
        Ok(resp) => {
            let mut resp = resp;
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("no-store"),
            );
            resp
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("取音轨失败: {e:#}")),
    }
}

async fn api_img(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let raw = qparam(&q, "url").trim().to_owned();
    if raw.is_empty() {
        return err(StatusCode::BAD_REQUEST, "缺少图片地址");
    }
    let mut url = pic_url(&raw);
    if let Some(w) = q.get("w") {
        let w = w.trim();
        if !w.is_empty() {
            let width = match w.parse::<u32>() {
                Ok(v) if (1..=1200).contains(&v) => v,
                _ => return err(StatusCode::BAD_REQUEST, "w 参数无效"),
            };
            let host = reqwest::Url::parse(&url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            if host.ends_with("hdslb.com") || host.ends_with("biliimg.com") {
                let base = url.split('@').next().unwrap_or(&url).to_owned();
                let height = ((width as f64) * 9.0 / 16.0).round().max(1.0) as u32;
                url = format!("{base}@{width}w_{height}h_1c.webp");
            }
        }
    }
    match state.media.image(&url).await {
        Ok((mime, data)) => {
            let mut resp = Response::new(Body::from(data));
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, header::HeaderValue::from_static(mime));
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("max-age=86400"),
            );
            resp
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("图片获取失败：{e:#}")),
    }
}

// ------------------------------------------------------------------ 任务 / 文件

async fn api_tasks(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(tasks::task_snapshot(&state, false).0)
}

async fn task_events(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let stream = futures_util::stream::unfold(
        (None::<broadcast::Receiver<TaskEvent>>, None::<Instant>),
        move |(mut receiver, mut retry)| {
            let state = state.clone();
            async move {
                let change = match &mut receiver {
                    None => TaskEvent::Reset,
                    Some(rx) => tokio::select! {
                        biased;
                        _ = state.shutdown.cancelled() => return None,
                        // 仅在 SQLite 写入失败时重试，不定时查询正常队列。
                        _ = async { if let Some(at) = retry { tokio::time::sleep_until(at).await } }, if retry.is_some() => TaskEvent::Reset,
                        change = rx.recv() => match change {
                            Ok(change) => change,
                            Err(broadcast::error::RecvError::Lagged(_)) => TaskEvent::Reset,
                            Err(broadcast::error::RecvError::Closed) => return None,
                        }
                    },
                };
                let (name, data) = match change {
                    TaskEvent::Reset => {
                        let (snapshot, rx) = tasks::task_snapshot(&state, true);
                        receiver = rx;
                        retry = (!snapshot["storage_error"].is_null())
                            .then(|| Instant::now() + TimeSpan::from_secs(5));
                        ("snapshot", snapshot)
                    }
                    TaskEvent::Upsert(tasks) => {
                        let items: Vec<_> = tasks
                            .iter()
                            .map(|t| tasks::task_json(t, &state.store))
                            .collect();
                        ("upsert", json!({"items": items}))
                    }
                    TaskEvent::Progress {
                        id,
                        percent,
                        got,
                        total,
                    } => (
                        "progress",
                        json!({"id":id, "percent":percent, "got":got, "total":total}),
                    ),
                };
                let event = Event::default().event(name).data(data.to_string());
                Some((Ok::<_, Infallible>(event), (receiver, retry)))
            }
        },
    );
    (
        [
            (header::CACHE_CONTROL, "no-cache, no-transform"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Sse::new(stream).keep_alive(KeepAlive::new().interval(TimeSpan::from_secs(15))),
    )
}

fn audio_mime(ext: &str) -> &'static str {
    match ext {
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aac" => "audio/aac",
        "opus" => "audio/ogg",
        "ogg" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

fn rfc5987(name: &str) -> String {
    percent_encode(name)
}

async fn api_file(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let id = qparam(&q, "id").trim().to_owned();
    let task = state
        .tasks
        .lock()
        .ok()
        .and_then(|map| map.get(&id).cloned());
    let Some(task) = task else {
        return err(StatusCode::NOT_FOUND, "任务不存在");
    };
    let path = std::path::PathBuf::from(&task.path);
    if task.stage != "done" || path.is_symlink() || !tasks::is_allowed_existing_file(&state, &path)
    {
        return err(StatusCode::NOT_FOUND, "文件不存在");
    }
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return err(StatusCode::NOT_FOUND, "文件无法读取");
    };
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| task.file_name.clone());
    let disposition = format!("attachment; filename*=UTF-8''{}", rfc5987(&name));
    let range = headers.get(header::RANGE).and_then(|r| r.to_str().ok());
    let Ok(mut resp) = crate::media::local(file, range, audio_mime(&ext)).await else {
        return err(StatusCode::NOT_FOUND, "文件无法读取");
    };
    let headers = resp.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    if let Ok(value) = header::HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    resp
}

// ------------------------------------------------------------------ 动作

async fn api_download(
    State(state): State<Arc<AppState>>,
    payload: Result<Json<DownloadReq>, JsonRejection>,
) -> Response {
    let Json(req) = match payload {
        Ok(v) => v,
        Err(e) => {
            return err(
                StatusCode::BAD_REQUEST,
                format!("JSON 参数无效：{}", e.body_text()),
            );
        }
    };
    match tasks::enqueue_download(&state, req) {
        Ok((ids, naming)) => {
            let out_dir = state.out_dir();
            Json(json!({
                "ok": true, "ids": ids,
                "out_dir": out_dir.to_string_lossy(),
                "naming": naming,
            }))
            .into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

fn body_str(body: &Value, key: &str) -> String {
    body.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned()
}

async fn api_retag(
    State(state): State<Arc<AppState>>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = payload else {
        return err(StatusCode::BAD_REQUEST, "JSON 参数无效");
    };
    match tasks::apply_retag(
        &state,
        &body_str(&body, "id"),
        &body_str(&body, "artist"),
        &body_str(&body, "title"),
        &body_str(&body, "album"),
        &body_str(&body, "cover_url"),
        "",
    )
    .await
    {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"ok": false, "error": e})),
        )
            .into_response(),
    }
}

async fn api_autorename(
    State(state): State<Arc<AppState>>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = payload else {
        return err(StatusCode::BAD_REQUEST, "JSON 参数无效");
    };
    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let apply = body.get("apply").and_then(Value::as_bool).unwrap_or(false);
    let scan = body.get("scan").and_then(Value::as_bool).unwrap_or(false);
    Json(tasks::autorename(&state, &ids, apply, scan).await).into_response()
}

const HEADLESS_HINT: &str = "这是无桌面环境（如 Docker），请按路径去容器挂载目录里找";
const HEADLESS_HINT_DIR: &str = "这是无桌面环境（如 Docker），请直接进挂载目录查看";

fn which(bin: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(bin))
            .find(|p| p.is_file())
    })
}

/// 在桌面环境里定位文件；容器 / 无 GUI 环境返回 false，由前端提示路径。
fn open_in_file_manager(path: &std::path::Path, select: bool) -> bool {
    let mut command = if cfg!(target_os = "macos") {
        match which("open") {
            Some(bin) => {
                let mut c = std::process::Command::new(bin);
                if select {
                    c.arg("-R");
                }
                c.arg(path);
                c
            }
            None => return false,
        }
    } else if let Some(bin) = which("xdg-open") {
        let mut c = std::process::Command::new(bin);
        if select {
            c.arg(path.parent().unwrap_or(path));
        } else {
            c.arg(path);
        }
        c
    } else if let Some(bin) = which("explorer") {
        let mut c = std::process::Command::new(bin);
        if select {
            c.arg("/select,");
        }
        c.arg(path);
        c
    } else {
        return false;
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command.spawn().is_ok()
}

async fn api_reveal(
    State(state): State<Arc<AppState>>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = payload else {
        return err(StatusCode::BAD_REQUEST, "JSON 参数无效");
    };
    let id = body_str(&body, "id");
    let task = state
        .tasks
        .lock()
        .ok()
        .and_then(|map| map.get(&id).cloned());
    if let Some(task) = task
        && !task.path.is_empty()
        && !std::path::Path::new(&task.path).is_symlink()
        && tasks::is_allowed_existing_file(&state, std::path::Path::new(&task.path))
        && tokio::fs::try_exists(&task.path).await.unwrap_or(false)
    {
        let ok = open_in_file_manager(std::path::Path::new(&task.path), true);
        return Json(json!({
            "ok": ok,
            "path": task.path,
            "hint": if ok { "" } else { HEADLESS_HINT },
        }))
        .into_response();
    }
    err(StatusCode::NOT_FOUND, "文件不存在")
}

async fn api_open_dir(State(state): State<Arc<AppState>>) -> Response {
    let out_dir = state.out_dir();
    if !tasks::is_allowed_existing_path(&state, &out_dir) {
        return err(StatusCode::FORBIDDEN, "下载目录超出允许的范围");
    }
    let _ = tokio::fs::create_dir_all(&out_dir).await;
    if !tasks::is_allowed_existing_path(&state, &out_dir) {
        return err(StatusCode::FORBIDDEN, "下载目录超出允许的范围");
    }
    let ok = open_in_file_manager(&out_dir, false);
    Json(json!({
        "ok": ok,
        "path": out_dir.to_string_lossy(),
        "hint": if ok { "" } else { HEADLESS_HINT_DIR },
    }))
    .into_response()
}

async fn api_task(State(state): State<Arc<AppState>>, Json(body): Json<Value>) -> Response {
    match tasks::control(&state, &body_str(&body, "id"), &body_str(&body, "action")) {
        Ok(()) => Json(json!({"ok":true})).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}
async fn api_clear_failed(State(state): State<Arc<AppState>>) -> Response {
    let mut queue = state.tasks.lock().unwrap();
    let before = queue.len();
    match queue.clear(true) {
        Ok(()) => Json(json!({"ok":true,"removed":before-queue.len()})).into_response(),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, format!("清理失败 {e:#}")),
    }
}

async fn api_clear(State(state): State<Arc<AppState>>) -> Response {
    if let Err(e) = state.tasks.lock().unwrap().clear_finished() {
        return err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("清空任务失败 {e:#}"),
        );
    }
    Json(json!({"ok": true})).into_response()
}

// ------------------------------------------------------------------ 识别 / 配置 / 登录

async fn api_lookup(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let mut title = qparam(&q, "title").trim().to_owned();
    let artist = qparam(&q, "artist").trim().to_owned();
    let mut dur = to_sec(qparam(&q, "duration"));
    let mut bvid = qparam(&q, "bvid").trim().to_owned();
    let qid = qparam(&q, "id").trim().to_owned();
    let mut up = String::new();
    if !qid.is_empty() {
        let task = state
            .tasks
            .lock()
            .ok()
            .and_then(|map| map.get(&qid).cloned());
        if let Some(task) = task {
            up = if !task.up_name.trim().is_empty() {
                task.up_name.clone()
            } else {
                task.author.clone()
            };
            if !task.path.is_empty()
                && !std::path::Path::new(&task.path).is_symlink()
                && tasks::is_allowed_existing_file(&state, std::path::Path::new(&task.path))
                && std::path::Path::new(&task.path).exists()
            {
                let real = convert::probe_duration(std::path::Path::new(&task.path)).await;
                if real > 0.0 {
                    dur = real.round() as u64;
                }
                if title.is_empty() {
                    title = if !task.vid_title.trim().is_empty() {
                        task.vid_title.clone()
                    } else {
                        task.title.clone()
                    };
                }
                if bvid.is_empty() {
                    bvid = task.bvid.clone();
                }
            }
        }
    }
    if !bvid.is_empty()
        && title.is_empty()
        && let Ok(bv) = bvid.parse::<Bvid>()
        && let Ok(view) = state.bili().view(&bv).await
    {
        title = view.title.clone();
        if dur == 0 {
            dur = view.pages.iter().map(|p| p.duration).sum();
        }
    }
    if title.is_empty() {
        return err(StatusCode::BAD_REQUEST, "缺少标题");
    }
    let query = Query {
        title: title.clone(),
        artist: artist.clone(),
        seconds: dur,
        up,
        context: String::new(),
    };
    match lookup::lookup(query, false).await {
        Ok(value) => Json(json!({
            "items": value["items"],
            "query": {"title": title, "artist": artist, "duration": dur},
        }))
        .into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, format!("{e:#}")),
    }
}

async fn api_guess(AxumQuery(q): AxumQuery<HashMap<String, String>>) -> Json<Value> {
    let raw = qparam(&q, "title");
    Json(json!({"title": naming::guess_title(raw), "artist": naming::guess_artist(raw)}))
}

async fn api_cover(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    let id = qparam(&q, "id").trim().to_owned();
    let task = state
        .tasks
        .lock()
        .ok()
        .and_then(|map| map.get(&id).cloned());
    let Some(task) = task else {
        return err(StatusCode::NOT_FOUND, "文件不存在");
    };
    let cover_path = std::path::Path::new(&task.path);
    if task.stage != "done"
        || cover_path.is_symlink()
        || !tasks::is_allowed_existing_file(&state, cover_path)
    {
        return err(StatusCode::NOT_FOUND, "文件不存在");
    }
    match convert::extract_cover(std::path::Path::new(&task.path)).await {
        Some(bytes) => {
            let mut resp = Response::new(Body::from(bytes));
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("image/jpeg"),
            );
            resp.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("max-age=300"),
            );
            resp
        }
        None => err(StatusCode::NOT_FOUND, "没有封面"),
    }
}

async fn api_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    let naming = tasks::Naming::load(&state.store);
    let login = check_login(&state).await;
    let out_dir = state.out_dir();
    let out_text = out_dir.to_string_lossy();
    let mut obj = json!({
        "out_dir": out_text,
        "out_dir_host": tasks::host_path(&state.store, &out_text),
        "out_roots": tasks::out_roots_json(&state),
        "workers": state.workers,
        "format": "auto",
        "video_dir": out_dir.join("视频"),
        "naming": naming,
    });
    if let (Some(target), Some(extra)) = (obj.as_object_mut(), login.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    Json(obj)
}

async fn api_fs(
    State(state): State<Arc<AppState>>,
    AxumQuery(q): AxumQuery<HashMap<String, String>>,
) -> Response {
    match tasks::list_out_dirs(&state, qparam(&q, "path")) {
        Ok(value) => Json(value).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_outdir(
    State(state): State<Arc<AppState>>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = payload else {
        return err(StatusCode::BAD_REQUEST, "JSON 参数无效");
    };
    let create = body.get("create").and_then(Value::as_bool).unwrap_or(false);
    match tasks::set_out_dir(&state, &body_str(&body, "path"), create) {
        Ok(value) => Json(value).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

#[path = "qr_login.rs"]
mod qr_login;

async fn api_login(
    State(state): State<Arc<AppState>>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = payload else {
        return err(StatusCode::BAD_REQUEST, "JSON 参数无效");
    };
    if std::env::var("BILI_SESSDATA").is_ok_and(|s| !s.trim().is_empty()) {
        return err(
            StatusCode::CONFLICT,
            "登录由服务器的 BILI_SESSDATA 环境变量配置",
        );
    }
    let Some(sess) = body.get("sessdata").and_then(Value::as_str) else {
        return err(StatusCode::BAD_REQUEST, "缺少 sessdata 字段");
    };
    save_login(&state, sess.trim().to_owned()).await
}

async fn save_login(state: &AppState, sess: String) -> Response {
    if !sess.is_empty() {
        let probe = match crate::bili::Bili::with_cookie(&sess) {
            Ok(p) => p,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"ok": false, "error": format!("SESSDATA 格式无效：{e}")})),
                )
                    .into_response();
            }
        };
        let (uname, vip) = match probe.account_info().await {
            Ok(info) => info,
            Err(_) => {
                return err(
                    StatusCode::BAD_REQUEST,
                    "无法验证 B 站账号，请检查登录状态或网络",
                );
            }
        };
        if let Err(e) = state.store.update(&[("sessdata", Some(Value::from(sess)))]) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"ok": false, "error": format!("保存配置失败：{e}")})),
            )
                .into_response();
        }
        state.swap_bili(probe);
        return Json(json!({"ok":true,"logged_in":true,"uname":uname,"vip":vip})).into_response();
    } else {
        if let Err(e) = state.store.update(&[("sessdata", None)]) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"ok": false, "error": format!("保存配置失败：{e}")})),
            )
                .into_response();
        }
        match crate::bili::Bili::with_cookie("") {
            Ok(b) => state.swap_bili(b),
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"ok": false, "error": e.to_string()})),
                )
                    .into_response();
            }
        }
    }
    let login = check_login(state).await;
    let mut obj = json!({"ok": true});
    if let (Some(target), Some(extra)) = (obj.as_object_mut(), login.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    Json(obj).into_response()
}
