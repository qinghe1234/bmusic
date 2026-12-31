//! 不访问外部媒体，测试服务器只提供本地生成的静音和纯色封面。
use super::*;
use crate::{bili::Bili, media::Media};
use reqwest::Client;
use std::{
    path::Path,
    sync::{
        Mutex, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Semaphore;

async fn server(app: Router) -> String {
    let sock = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(sock, app).await.unwrap();
    });
    format!("http://{addr}")
}

fn fixture(root: &Path) -> Arc<AppState> {
    test_state(root)
        .start_web(&root.join("tasks.sqlite3"))
        .unwrap()
}

fn test_state(root: &Path) -> AppState {
    AppState {
        bili: RwLock::new(Arc::new(Bili::with_cookie("").unwrap())),
        media: Media::new(root.join("cache"), 1024 * 1024).unwrap(),
        out_dir: std::sync::RwLock::new(root.join("out")),
        store: config::Store::new(root.join("test.json")),
        tasks: Mutex::new(Default::default()),
        sem: Arc::new(Semaphore::new(1)),
        workers: 1,
        outputs: std::array::from_fn(|_| Default::default()),
        edits: Default::default(),
        shutdown: Default::default(),
    }
}

#[tokio::test]
async fn embedded_ui_loads_without_an_external_static_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let url = server(router(fixture(tmp.path()))).await;
    let client = Client::builder().no_proxy().build().unwrap();
    let home = client.get(&url).send().await.unwrap();
    let csp = home.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(csp.contains("script-src 'self'"));
    let html = home.text().await.unwrap();
    assert!(html.contains("assets/studio.js") && html.contains("assets/studio.css"));
    for (file, mime) in [
        ("studio.js", "text/javascript"),
        ("studio.css", "text/css"),
        ("mark.svg", "image/svg+xml"),
        ("dusk.webp", "image/webp"),
        ("genres.webp", "image/webp"),
    ] {
        let res = client
            .get(format!("{url}/assets/{file}"))
            .send()
            .await
            .unwrap();
        assert!(res.status().is_success());
        assert!(
            res.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with(mime)
        );
        assert!(!res.bytes().await.unwrap().is_empty());
    }
    let missing = client
        .get(format!("{url}/assets/config.json"))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
}

async fn seed(state: &AppState, url: &str, rate: u64) {
    seed_media(state, url, rate, json!([])).await;
}

async fn seed_media(state: &AppState, url: &str, rate: u64, video: Value) {
    let view = json!({"bvid":"BV1bx411c7ux","aid":10,"cid":20,"videos":1,"title":"测试样本","pic":"",
        "owner":{"name":"测试用户","mid":1,"face":""},
        "stat":{"aid":10,"view":0,"danmaku":0,"reply":0,"coin":0,"share":0,"like":0},
        "pages":[{"cid":20,"page":1,"part":"测试样本","duration":5}]});
    let dash = json!({"video":video,"duration":5,"audio":[{"id":rate,"baseUrl":url,"backupUrl":null,
        "bandwidth":rate,"mimeType":"audio/mp4","codecs":"mp4a.40.2"}]});
    state
        .bili()
        .seed(
            serde_json::from_value(view).unwrap(),
            serde_json::from_value(dash).unwrap(),
        )
        .await;
}

async fn post_json(client: &Client, url: String, data: Value) -> Value {
    let res = client.post(url).json(&data).send().await.unwrap();
    let code = res.status();
    let obj = res.json::<Value>().await.unwrap();
    assert!(code.is_success(), "{obj}");
    obj
}

fn request(fmt: &str) -> Value {
    json!({"items":[{"bvid":"BV1bx411c7ux","part":1,"artist":"测试用户","custom_title":"静音","album":"测试专辑"}],
        "format":fmt,"auto_guess":false,"save_cover":true})
}

async fn finish(client: &Client, base: &str, id: &str) -> Value {
    for _ in 0..400 {
        let value = client
            .get(format!("{base}/api/tasks"))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        let task = value["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["id"] == id)
            .unwrap();
        match task["stage"].as_str().unwrap() {
            "done" | "cancelled" => return task.clone(),
            "error" => panic!("{task}"),
            _ => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    panic!("等待任务超时")
}

async fn events(state: &Arc<AppState>) -> axum::body::BodyDataStream {
    let response = task_events(State(state.clone())).await.into_response();
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/event-stream"
    );
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    response.into_body().into_data_stream()
}

async fn event(stream: &mut axum::body::BodyDataStream, name: &str) -> Value {
    use futures_util::StreamExt;
    let bytes = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let frame = std::str::from_utf8(&bytes).unwrap();
    let mut lines = frame.lines();
    assert_eq!(lines.next().unwrap(), format!("event: {name}"));
    serde_json::from_str(lines.next().unwrap().strip_prefix("data: ").unwrap()).unwrap()
}

#[tokio::test]
async fn task_events_sync_tabs_reconnect_cancel_and_shutdown() {
    use futures_util::StreamExt;
    let tmp = tempfile::tempdir().unwrap();
    let state = fixture(tmp.path());
    let _block = state.sem.acquire().await.unwrap();
    let mut first = events(&state).await;
    let mut second = events(&state).await;
    for stream in [&mut first, &mut second] {
        assert_eq!(event(stream, "snapshot").await["items"], json!([]));
    }
    let (ids, _) =
        tasks::enqueue_download(&state, serde_json::from_value(request("mp3")).unwrap()).unwrap();
    let id = &ids[0];
    for stream in [&mut first, &mut second] {
        let data = event(stream, "upsert").await;
        let t = &data["items"][0];
        assert_eq!(t["stage"], "queue");
        assert!(t.get("template").is_none() && t.get("cover_url").is_none());
    }
    drop(second);
    {
        let mut queue = state.tasks.lock().unwrap();
        queue.change(id, |t| {
            t.stage = "download".into();
            t.total = 1000
        });
        queue.change(id, |t| {
            t.got = 325;
            t.percent = 32.5
        });
    }
    assert_eq!(
        event(&mut first, "upsert").await["items"][0]["stage"],
        "download"
    );
    assert_eq!(
        event(&mut first, "progress").await,
        json!({"id":id,"percent":32.5,"got":325,"total":1000})
    );
    let mut second = events(&state).await;
    assert_eq!(event(&mut second, "snapshot").await["items"][0]["got"], 325);
    tasks::control(&state, id, "cancel").unwrap();
    for stream in [&mut first, &mut second] {
        for stage in ["cancelling", "cancelled"] {
            assert_eq!(event(stream, "upsert").await["items"][0]["stage"], stage);
        }
    }
    tasks::control(&state, id, "retry").unwrap();
    let reset = event(&mut first, "upsert").await;
    assert_eq!(reset["items"][0]["stage"], "queue");
    assert_eq!(reset["items"][0]["got"], 0);
    tasks::control(&state, id, "cancel").unwrap();
    for _ in 0..2 {
        event(&mut first, "upsert").await;
    }
    state.tasks.lock().unwrap().clear_finished().unwrap();
    assert_eq!(event(&mut first, "snapshot").await["items"], json!([]));
    state.shutdown.cancel();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), first.next())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn lagged_event_stream_resumes_from_latest_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let state = Arc::new(test_state(tmp.path()));
    let _block = state.sem.acquire().await.unwrap();
    let mut stream = events(&state).await;
    event(&mut stream, "snapshot").await;
    let (ids, _) =
        tasks::enqueue_download(&state, serde_json::from_value(request("mp3")).unwrap()).unwrap();
    {
        let mut queue = state.tasks.lock().unwrap();
        for i in 0..160 {
            queue.change(&ids[0], |t| t.status = i.to_string());
        }
    }
    assert_eq!(
        event(&mut stream, "snapshot").await["items"][0]["status"],
        "159"
    );
    state
        .tasks
        .lock()
        .unwrap()
        .change(&ids[0], |t| t.stage = "info".into());
    assert_eq!(
        event(&mut stream, "upsert").await["items"][0]["stage"],
        "info"
    );
}

#[tokio::test]
async fn queued_cancel_retry_and_origin() {
    let tmp = tempfile::tempdir().unwrap();
    let state = fixture(tmp.path());
    let _block = state.sem.acquire().await.unwrap();
    let base = server(router(state.clone())).await;
    let client = Client::builder().no_proxy().build().unwrap();
    let bad = client
        .post(format!("{base}/api/clear"))
        .header("Origin", "https://example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 403);
    // fnOS 统一网关的 Host 会去掉端口（Host $host），Origin 仍带 :5666。
    let gateway = client
        .post(format!("{base}/api/clear"))
        .header("Origin", "http://127.0.0.1:5666")
        .send()
        .await
        .unwrap();
    assert_eq!(gateway.status(), 200);
    let cross_site = client
        .post(format!("{base}/api/clear"))
        .header("Origin", "http://127.0.0.1:5666")
        .header("Sec-Fetch-Site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(cross_site.status(), 403);
    let same_site = client
        .post(format!("{base}/api/clear"))
        .header("Origin", "http://127.0.0.1:5666")
        .header("Sec-Fetch-Site", "same-site")
        .send()
        .await
        .unwrap();
    assert_eq!(same_site.status(), 403);
    let mut bad = request("mp3");
    bad["items"][0]["cover_url"] = json!("/etc/hosts");
    assert_eq!(
        client
            .post(format!("{base}/api/download"))
            .json(&bad)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    let res = post_json(&client, format!("{base}/api/download"), request("mp3")).await;
    let id = res["ids"][0].as_str().unwrap();
    for action in ["cancel", "retry", "cancel"] {
        post_json(
            &client,
            format!("{base}/api/task"),
            json!({"id":id,"action":action}),
        )
        .await;
        if action == "cancel" {
            assert_eq!(finish(&client, &base, id).await["stage"], "cancelled")
        }
    }
    post_json(&client, format!("{base}/api/clear"), json!({})).await;
    assert!(state.tasks.lock().unwrap().is_empty());
    let db = rusqlite::Connection::open(tmp.path().join("tasks.sqlite3")).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM tasks", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn gateway_requires_admin_and_only_exempts_exact_health_path() {
    let app = Router::new()
        .route("/healthz", get(health))
        .route("/app/bmusic/healthz", get(health))
        .route("/api/ping", get(|| async { "ok" }))
        .fallback(not_found)
        .layer(axum::middleware::from_fn(require_gateway_admin));
    let base = server(app).await;
    let client = Client::builder().no_proxy().build().unwrap();
    assert_eq!(
        client
            .get(format!("{base}/healthz"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        client
            .get(format!("{base}/app/bmusic/healthz"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    for path in ["/api/ping", "/api/not-healthz"] {
        assert_eq!(
            client
                .get(format!("{base}{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
    }
    let not_admin = client
        .get(format!("{base}/api/ping"))
        .header("X-Trim-Userid", "1000")
        .header("X-Trim-Isadmin", "false")
        .send()
        .await
        .unwrap();
    assert_eq!(not_admin.status(), 403);
    let admin = client
        .get(format!("{base}/api/ping"))
        .header("X-Trim-Userid", "1000")
        .header("X-Trim-Isadmin", "true")
        .send()
        .await
        .unwrap();
    assert_eq!(admin.status(), 200);
}

// 在单线程运行时退出时丢弃尚未调度的 future，模拟服务意外退出。
#[test]
fn restart_keeps_history_recovers_work_and_respects_cancel() {
    use crate::task_store::TaskQueue;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("tasks.sqlite3");
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    };
    let ids = runtime().block_on(async {
        let state = fixture(root);
        assert!(TaskQueue::open(&path).is_err());
        let mut data = request("flac");
        data["template"] = json!("{title} - {up}");
        data["tag_mode"] = json!("off");
        data["items"][0]["cover_url"] = json!("https://i0.hdslb.com/cover.jpg");
        data["items"] = json!(vec![data["items"][0].clone(); 8]);
        let (ids, _) =
            tasks::enqueue_download(&state, serde_json::from_value(data).unwrap()).unwrap();
        for (id, stage) in ids.iter().zip([
            "queue",
            "download",
            "convert",
            "info",
            "done",
            "error",
            "cancelled",
        ]) {
            state.tasks.lock().unwrap().change(id, |task| {
                task.stage = stage.into();
                if stage == "download" {
                    task.percent = 50.;
                    task.got = 500;
                    task.total = 1000;
                }
                if stage == "error" {
                    task.error = "下载失败".into();
                }
                if stage == "done" {
                    task.path = "文件.flac".into();
                    task.size = 2048;
                }
            });
        }
        tasks::control(&state, &ids[7], "cancel").unwrap();
        ids
    });
    {
        let (mut queue, pending) = TaskQueue::open(&path).unwrap();
        assert_eq!(pending.len(), 4);
        for id in &ids[..4] {
            let task = &queue[id];
            assert!(pending.contains(id));
            assert_eq!(task.stage, "queue");
            assert_eq!(task.template, "{title} - {up}");
            assert_eq!(task.format, "flac");
            assert_eq!(task.tag_mode, "off");
            assert!(!task.auto_guess);
            assert_eq!(task.cover_url, "https://i0.hdslb.com/cover.jpg");
            let visible = tasks::task_json(task, &config::Store::new(root.join("test.json")));
            assert!(visible.get("cover_url").is_none());
        }
        assert_eq!(queue[&ids[4]].size, 2048);
        assert_eq!(queue[&ids[5]].error, "下载失败");
        assert_eq!(queue[&ids[6]].stage, "cancelled");
        assert_eq!(queue[&ids[7]].stage, "cancelled");
        queue.clear_finished().unwrap();
    }
    runtime().block_on(async {
        let state = test_state(root);
        // 让恢复后的任务只接触本机，验证确实重新执行且失败后不会循环重试。
        let src =
            server(Router::new().route("/offline", get(async || StatusCode::SERVICE_UNAVAILABLE)))
                .await;
        seed(&state, &format!("{src}/offline"), 128000).await;
        let state = state.start_web(&path).unwrap();
        assert_eq!(state.tasks.lock().unwrap().len(), 4);
        for _ in 0..200 {
            if state
                .tasks
                .lock()
                .unwrap()
                .values()
                .all(|t| t.stage == "error")
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("恢复的任务没有重新执行")
    });
    let (queue, pending) = TaskQueue::open(&path).unwrap();
    assert!(pending.is_empty());
    assert!(queue.values().all(|t| t.error.contains("503")));
}

#[tokio::test]
async fn sqlite_failure_rejects_batch_without_launching_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let state = fixture(dir.path());
    let mut receiver = state.tasks.lock().unwrap().subscribe();
    let db = rusqlite::Connection::open(dir.path().join("tasks.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_second BEFORE INSERT ON tasks
        WHEN (SELECT count(*) FROM tasks) > 0 BEGIN SELECT RAISE(ABORT,'test'); END;",
    )
    .unwrap();
    let mut data = request("mp3");
    data["items"] = json!(vec![data["items"][0].clone(); 2]);
    assert!(tasks::enqueue_download(&state, serde_json::from_value(data).unwrap()).is_err());
    assert!(matches!(
        receiver.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    assert!(state.tasks.lock().unwrap().is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM tasks", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn clear_failed_preserves_done_active_and_sqlite() {
    let tmp = tempfile::tempdir().unwrap();
    let state = fixture(tmp.path());
    let _permit = state.sem.acquire().await.unwrap();
    let mut req = request("auto");
    req["items"] = json!(vec![req["items"][0].clone(); 4]);
    let (ids, _) = tasks::enqueue_download(&state, serde_json::from_value(req).unwrap()).unwrap();
    for (id, stage) in ids.iter().zip(["done", "queue", "error", "cancelled"]) {
        state
            .tasks
            .lock()
            .unwrap()
            .change(id, |t| t.stage = stage.into());
    }
    let base = server(router(state.clone())).await;
    let http = Client::builder().no_proxy().build().unwrap();
    let result = post_json(&http, format!("{base}/api/clear-failed"), json!({})).await;
    assert_eq!(result["removed"], 2);
    let queue = state.tasks.lock().unwrap();
    assert!(queue.contains_key(&ids[0]) && queue.contains_key(&ids[1]) && queue.len() == 2);
    let db = rusqlite::Connection::open(tmp.path().join("tasks.sqlite3")).unwrap();
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM tasks WHERE stage IN ('done','queue')",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM tasks", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn auto_audio_and_optional_video_use_independent_files_and_streams() {
    let Ok(ff) = convert::ffmpeg_bin() else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let state = fixture(tmp.path());
    let make = |src: &str, codec: &str, name: &str| {
        let path = tmp.path().join(name);
        assert!(
            std::process::Command::new(&ff)
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    src,
                    "-t",
                    "5",
                    "-c",
                    codec
                ])
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        std::fs::read(path).unwrap()
    };
    let image = make("testsrc2=size=160x90:rate=10", "mpeg4", "video.mp4");
    let audio = make("anullsrc=r=44100:cl=stereo", "aac", "audio.m4a");
    let src = server(
        Router::new()
            .route(
                "/sound",
                get(move || {
                    let data = audio.clone();
                    async move { data }
                }),
            )
            .route(
                "/image",
                get(move || {
                    let data = image.clone();
                    async move { data }
                }),
            ),
    )
    .await;
    seed_media(&state,&format!("{src}/sound"),192000,json!([{"id":80,"baseUrl":format!("{src}/image"),"bandwidth":900000,"mimeType":"video/mp4","codecs":"mp4v","height":90}])).await;
    let base = server(router(state.clone())).await;
    let http = Client::builder().no_proxy().build().unwrap();
    let preview = http
        .get(format!("{base}/api/preview?bvid=BV1bx411c7ux"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(!preview.to_string().contains("/image"));
    let picture = http
        .get(format!("{base}{}", preview["video_src"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert_eq!(picture.headers()[header::CONTENT_TYPE], "video/mp4");
    assert!(picture.bytes().await.unwrap().len() > 1024);
    let mut req = request("auto");
    req.as_object_mut().unwrap().remove("format");
    req["save_video"] = json!(true);
    let result = post_json(&http, format!("{base}/api/download"), req).await;
    let ids = result["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    let audio = finish(&http, &base, ids[0].as_str().unwrap()).await;
    let video = finish(&http, &base, ids[1].as_str().unwrap()).await;
    assert_eq!(audio["format"], "m4a");
    assert_eq!(audio["lossless"], false);
    assert_eq!(video["format"], "mp4");
    let path = Path::new(video["path"].as_str().unwrap());
    assert_eq!(path.parent().unwrap(), state.out_dir().join("视频"));
    assert_eq!(video["duration"], 5);
    let check = std::process::Command::new(&ff)
        .args(["-nostdin", "-loglevel", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:v:0", "-map", "0:a:0", "-c", "copy", "-f", "null", "-",
        ])
        .status()
        .unwrap();
    assert!(check.success());
    let range = http
        .get(format!("{base}/api/file?id={}", ids[1].as_str().unwrap()))
        .header("Range", "bytes=0-31")
        .send()
        .await
        .unwrap();
    assert_eq!(range.status(), 206);
    assert_eq!(range.headers()[header::CONTENT_TYPE], "video/mp4");
    assert_eq!(range.bytes().await.unwrap().len(), 32);
}

#[tokio::test]
async fn silence_download_stream_cache_edit_and_upgrade() {
    let Ok(ff) = convert::ffmpeg_bin() else {
        eprintln!("本机缺少 FFmpeg，跳过转码集成测试");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let state = fixture(tmp.path());
    let input = tmp.path().join("silence.m4a");
    let cover = tmp.path().join("cover.jpg");
    for (src, options, path) in [
        (
            "anullsrc=r=44100:cl=stereo",
            ["-t", "5", "-c:a", "aac"],
            &input,
        ),
        (
            "color=blue:size=400x400",
            ["-frames:v", "1", "-c:v", "mjpeg"],
            &cover,
        ),
    ] {
        let status = std::process::Command::new(&ff)
            .args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", src])
            .args(options)
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success())
    }
    let audio = std::fs::read(input).unwrap();
    let picture = std::fs::read(cover).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let hits = count.clone();
    let bytes = audio.clone();
    let src = server(
        Router::new()
            .route(
                "/sound",
                get(move || {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let body = bytes.clone();
                    async move { body }
                }),
            )
            .route(
                "/art",
                get(move || {
                    let body = picture.clone();
                    async move { body }
                }),
            ),
    )
    .await;
    seed(&state, &format!("{src}/sound"), 128000).await;
    let base = server(router(state.clone())).await;
    let http = Client::builder().no_proxy().build().unwrap();
    let submit = |req| async {
        let res = post_json(&http, format!("{base}/api/download"), req).await;
        finish(&http, &base, res["ids"][0].as_str().unwrap()).await
    };
    let mut changes = state.tasks.lock().unwrap().subscribe();
    let first = submit(request("m4a")).await;
    assert_eq!(first["stage"], "done");
    let mut converting = false;
    let mut measured = false;
    while let Ok(update) = changes.try_recv() {
        match update {
            TaskEvent::Upsert(items) if items[0].stage == "convert" => {
                assert_eq!(items[0].percent, 0.);
                converting = true;
            }
            TaskEvent::Progress { percent, .. } if converting => {
                assert!(percent > 0. && percent < 100.);
                measured = true;
            }
            _ => (),
        }
    }
    assert!(measured, "FFmpeg 未报告转码进度");
    drop(changes);
    let path = Path::new(first["path"].as_str().unwrap());
    assert_eq!(convert::read_meta(path).await.get("title").unwrap(), "静音");
    assert_eq!(first["duration"], 5);
    let pv = http
        .get(format!("{base}/api/preview?bvid=BV1bx411c7ux&part=1"))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let range = http
        .get(format!("{base}{}", pv["src"].as_str().unwrap()))
        .header("Range", "bytes=10-99")
        .send()
        .await
        .unwrap();
    assert_eq!(range.status(), 206);
    assert_eq!(&range.bytes().await.unwrap()[..], &audio[10..100]);
    let file_url = format!("{base}/api/file?id={}", first["id"].as_str().unwrap());
    let res = http
        .get(&file_url)
        .header("Range", "bytes=-8")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 206);
    assert_eq!(res.content_length(), Some(8));
    assert!(res.headers().contains_key("content-disposition"));
    assert_eq!(
        http.get(file_url)
            .header("Range", "bytes=999999-")
            .send()
            .await
            .unwrap()
            .status(),
        416
    );
    let dup = submit(request("m4a")).await;
    assert!(dup["note"].as_str().unwrap().contains("已在库里"));
    for fmt in ["mp3", "wav", "flac"] {
        let mut req = request(fmt);
        req["items"][0]["cover_url"] = json!(format!("{src}/art"));
        let t = submit(req).await;
        assert_eq!(t["stage"], "done");
        assert_eq!(t["has_cover"], fmt != "wav");
        assert!(Path::new(t["cover_file"].as_str().unwrap()).exists());
        if fmt == "mp3" {
            let resp = post_json(
                &http,
                format!("{base}/api/retag"),
                json!({"id":t["id"],"artist":"甲","title":"静音改名","album":"乙"}),
            )
            .await;
            let new_file = Path::new(resp["task"]["path"].as_str().unwrap());
            assert_eq!(
                convert::read_meta(new_file).await.get("title").unwrap(),
                "静音改名"
            );
            assert!(convert::has_cover(new_file).await);
            assert!(!Path::new(t["path"].as_str().unwrap()).exists());
            let db = rusqlite::Connection::open(tmp.path().join("tasks.sqlite3")).unwrap();
            let snapshot: String = db
                .query_row(
                    "SELECT snapshot FROM tasks WHERE id=?1",
                    [t["id"].as_str().unwrap()],
                    |r| r.get(0),
                )
                .unwrap();
            let saved: Value = serde_json::from_str(&snapshot).unwrap();
            assert_eq!(saved["title"], "静音改名");
            assert_eq!(saved["path"], resp["task"]["path"]);
        }
    }
    assert_eq!(count.load(Ordering::SeqCst), 1);
    seed(&state, &format!("{src}/sound"), 192000).await;
    let upgraded = submit(request("m4a")).await;
    assert_eq!(upgraded["path"], first["path"]);
    assert_eq!(upgraded["note"], "");
    assert_eq!(count.load(Ordering::SeqCst), 2);
    assert!(
        convert::read_meta(path)
            .await
            .get("comment")
            .unwrap()
            .contains("source_bps=192000")
    );
}
