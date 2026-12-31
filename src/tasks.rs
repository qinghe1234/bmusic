//! 应用状态、下载任务、改标签 / 自动整理，逻辑对齐 Python 版 server.py + downloader.py。

use std::{
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::{
    bili::{Bili, Track, parse_target, select_cid},
    config::{self, Store},
    convert, lookup,
    media::Media,
    naming::{self, DEFAULT_TEMPLATE, NameArgs},
    ranking::Query,
    task_store::{TaskEvent, TaskQueue},
    util::hex_lower,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Naming {
    pub template: String,
    pub subdir: String,
    pub tag_mode: String,
    pub save_cover: bool,
    pub auto_guess: bool,
}

impl Default for Naming {
    fn default() -> Self {
        Self {
            template: DEFAULT_TEMPLATE.to_owned(),
            subdir: "artist".to_owned(),
            tag_mode: "auto".to_owned(),
            save_cover: false,
            auto_guess: true,
        }
    }
}

impl Naming {
    pub fn load(store: &Store) -> Self {
        let cfg = store.load();
        let text = |key: &str, fallback: &str| {
            cfg.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(fallback)
                .to_owned()
        };
        Self {
            template: text("template", DEFAULT_TEMPLATE),
            subdir: {
                let v = text("subdir", "artist");
                if v == "none" {
                    "none".to_owned()
                } else {
                    "artist".to_owned()
                }
            },
            tag_mode: {
                let v = text("tag_mode", "auto");
                if matches!(v.as_str(), "auto" | "sq" | "hq" | "off") {
                    v
                } else {
                    "auto".to_owned()
                }
            },
            save_cover: cfg
                .get("save_cover")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            auto_guess: cfg
                .get("auto_guess")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        store.update(&[
            ("template", Some(Value::from(self.template.clone()))),
            ("subdir", Some(Value::from(self.subdir.clone()))),
            ("tag_mode", Some(Value::from(self.tag_mode.clone()))),
            ("save_cover", Some(Value::from(self.save_cover))),
            ("auto_guess", Some(Value::from(self.auto_guess))),
        ])
    }
}

pub struct AppState {
    pub bili: RwLock<Arc<Bili>>,
    pub media: Media,
    pub out_dir: RwLock<PathBuf>,
    pub store: Store,
    pub tasks: Mutex<TaskQueue>,
    pub sem: Arc<Semaphore>,
    pub workers: usize,
    pub outputs: [tokio::sync::Mutex<()>; 64],
    pub edits: tokio::sync::Mutex<()>,
    pub shutdown: CancellationToken,
}

impl AppState {
    pub fn start_web(mut self, path: &Path) -> Result<Arc<Self>> {
        let (queue, pending) = TaskQueue::open(path)?;
        self.tasks = Mutex::new(queue);
        let state = Arc::new(self);
        println!(
            "SQLite {}，恢复 {} 条未完成任务",
            path.display(),
            pending.len()
        );
        for id in pending {
            tokio::spawn(run_task(state.clone(), id));
        }
        Ok(state)
    }

    /// `out_override` 用于命令行 `--out`；优先级高于 `BMUSIC_OUT`。
    pub fn new_with_out(out_override: Option<PathBuf>) -> Result<Self> {
        let store = Store::new(config::default_path());
        let env_roots = env_allowed_roots();
        let mut out_dir = match out_override.filter(|p| !p.as_os_str().is_empty()) {
            Some(p) => config::expand_tilde(&p.to_string_lossy()),
            None => match store
                .get("out_dir")
                .and_then(|v| v.as_str().map(|s| s.trim().to_owned()))
                .filter(|v| !v.is_empty())
            {
                Some(saved) => config::expand_tilde(&saved),
                None => match std::env::var("BMUSIC_OUT") {
                    Ok(v) if !v.trim().is_empty() => config::expand_tilde(v.trim()),
                    _ => config::expand_tilde("~/Music/bilibili"),
                },
            },
        };
        if !env_roots.is_empty() {
            let current_ok = std::fs::canonicalize(&out_dir)
                .ok()
                .is_some_and(|real| env_roots.iter().any(|root| real.starts_with(root)));
            if !current_ok {
                if let Some(first) = env_roots.first() {
                    out_dir = first.clone();
                    let _ = store.update(&[(
                        "out_dir",
                        Some(Value::from(out_dir.to_string_lossy().into_owned())),
                    )]);
                }
            } else if let Ok(real) = std::fs::canonicalize(&out_dir) {
                out_dir = real;
            }
        }
        let workers = std::env::var("BMUSIC_WORKERS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|v| (1..=64).contains(v))
            .unwrap_or(3);
        let cache_max = std::env::var("BMUSIC_CACHE_MAX")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(1024 * 1024 * 1024);
        let cache_dir = match std::env::var("BMUSIC_CACHE_DIR") {
            Ok(v) if !v.trim().is_empty() => PathBuf::from(v.trim()),
            _ => std::env::temp_dir().join("bmusic-cache"),
        };
        let media = Media::new(cache_dir, cache_max)?;
        let cookie = config::configured_sessdata(&store);
        let bili = Bili::with_cookie(&cookie)
            .or_else(|e| {
                eprintln!("B 站会话不可用（{e}），暂以未登录状态启动");
                Bili::with_cookie("")
            })
            .context("无法初始化 B 站客户端")?;
        Ok(Self {
            bili: RwLock::new(Arc::new(bili)),
            media,
            out_dir: RwLock::new(out_dir),
            store,
            tasks: Mutex::new(TaskQueue::default()),
            sem: Arc::new(Semaphore::new(workers)),
            workers,
            outputs: std::array::from_fn(|_| Default::default()),
            edits: Default::default(),
            shutdown: CancellationToken::new(),
        })
    }

    pub fn bili(&self) -> Arc<Bili> {
        self.bili.read().unwrap().clone()
    }

    pub fn swap_bili(&self, bili: Bili) {
        *self.bili.write().unwrap() = Arc::new(bili);
    }

    pub fn out_dir(&self) -> PathBuf {
        self.out_dir.read().unwrap().clone()
    }

    pub fn set_out_dir(&self, dir: PathBuf) {
        *self.out_dir.write().unwrap() = dir;
    }
}

fn root_label(path: &Path) -> String {
    match path.to_string_lossy().as_ref() {
        "/music" => "bmusic 共享目录（默认）".into(),
        "/vol1" => "存储空间 1".into(),
        "/vol2" => "存储空间 2".into(),
        "/vol3" => "存储空间 3".into(),
        "/vol02" => "远程 / 外部存储".into(),
        other if other.ends_with("/@appshare/bmusic/music") => "bmusic 音乐目录".into(),
        other if other.ends_with("/@appshare/bmusic") => "bmusic 应用文件".into(),
        other => other.into(),
    }
}

fn append_env_roots(roots: &mut Vec<PathBuf>, raw: &str) {
    for part in raw.split([':', ';']) {
        if let Ok(p) = normalize_out_path(part) {
            let p = std::fs::canonicalize(&p).unwrap_or(p);
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    }
}

/// 解析可写入根目录：
/// - 独立部署：BMUSIC_ALLOWED_OUT_ROOTS；
/// - fnOS：用户在「应用设置 → 可访问文件」授权的目录来自
///   TRIM_DATA_ACCESSIBLE_PATHS，应用声明的共享目录来自 TRIM_DATA_SHARE_PATHS。
///
/// 三类变量都只由进程环境/应用包提供，普通业务请求无法修改。
fn env_allowed_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for key in [
        "BMUSIC_ALLOWED_OUT_ROOTS",
        "TRIM_DATA_ACCESSIBLE_PATHS",
        "TRIM_DATA_SHARE_PATHS",
    ] {
        if let Ok(raw) = std::env::var(key) {
            append_env_roots(&mut roots, &raw);
        }
    }
    roots
}

pub fn allowed_out_roots(state: &AppState) -> Vec<PathBuf> {
    let roots = env_allowed_roots();
    if !roots.is_empty() {
        return roots;
    }
    let current = state.out_dir();
    vec![std::fs::canonicalize(&current).unwrap_or(current)]
}

pub fn out_roots_json(state: &AppState) -> Vec<Value> {
    allowed_out_roots(state)
        .iter()
        .map(|r| json!({"path": r.to_string_lossy(), "name": root_label(r)}))
        .collect()
}

pub fn normalize_out_path(raw: &str) -> std::result::Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("请输入下载目录".into());
    }
    if raw.len() > 1024 || raw.contains('\0') {
        return Err("下载目录无效".into());
    }
    if !raw.starts_with('/') {
        return Err("请输入以 / 开头的绝对路径".into());
    }
    let mut out = PathBuf::from("/");
    for comp in Path::new(raw).components() {
        match comp {
            Component::RootDir | Component::CurDir => {}
            Component::Normal(part) => out.push(part),
            Component::ParentDir => return Err("目录路径不能包含 ..".into()),
            _ => return Err("下载目录无效".into()),
        }
    }
    Ok(out)
}

fn canonical_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .map(|root| std::fs::canonicalize(root).unwrap_or_else(|_| root.clone()))
        .collect()
}

fn path_in_roots(roots: &[PathBuf], path: &Path) -> bool {
    let roots = canonical_roots(roots);
    !roots.is_empty() && roots.iter().any(|root| path.starts_with(root))
}

/// 只对已存在路径做真实路径校验，符号链接一旦指向根目录之外即拒绝。
fn existing_path_in_roots(roots: &[PathBuf], path: &Path) -> bool {
    let Ok(real) = std::fs::canonicalize(path) else {
        return false;
    };
    path_in_roots(roots, &real)
}

fn roots_hint(roots: &[PathBuf]) -> String {
    roots
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("、")
}

/// 列出目录浏览器中的一个目录；空路径返回允许的根目录。
pub fn list_out_dirs(state: &AppState, raw: &str) -> std::result::Result<Value, String> {
    let roots = allowed_out_roots(state);
    if raw.trim().is_empty() {
        return Ok(json!({
            "path": "",
            "parent": Value::Null,
            "roots": out_roots_json(state),
            "dirs": [],
        }));
    }
    let path = normalize_out_path(raw)?;
    let canon = std::fs::canonicalize(&path).map_err(|_| "目录不存在或无法访问".to_string())?;
    if !canon.is_dir() {
        return Err("不是文件夹".into());
    }
    if !existing_path_in_roots(&roots, &canon) {
        return Err(format!(
            "只能选择这些目录及其子目录：{}",
            roots_hint(&roots)
        ));
    }
    let mut dirs: Vec<(String, String)> = Vec::new();
    if let Ok(reader) = std::fs::read_dir(&canon) {
        for entry in reader.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let child = entry.path();
            let Ok(meta) = std::fs::metadata(&child) else {
                continue;
            };
            if !meta.is_dir() {
                continue;
            }
            let Ok(real) = std::fs::canonicalize(&child) else {
                continue;
            };
            if !existing_path_in_roots(&roots, &real) {
                continue;
            }
            dirs.push((name, real.to_string_lossy().into_owned()));
        }
    }
    dirs.sort_by_key(|a| a.0.to_lowercase());
    let dirs: Vec<Value> = dirs
        .into_iter()
        .map(|(name, path)| json!({"name": name, "path": path}))
        .collect();
    let parent = canon.parent().and_then(|par| {
        if existing_path_in_roots(&roots, par) {
            Some(
                std::fs::canonicalize(par)
                    .unwrap_or_else(|_| par.to_path_buf())
                    .to_string_lossy()
                    .into_owned(),
            )
        } else {
            None
        }
    });
    Ok(json!({
        "path": canon.to_string_lossy(),
        "parent": parent,
        "roots": out_roots_json(state),
        "dirs": dirs,
    }))
}

/// 校验并持久化新的下载目录，同时更新当前进程的内存状态。
pub fn set_out_dir(
    state: &AppState,
    raw: &str,
    create: bool,
) -> std::result::Result<Value, String> {
    let roots = allowed_out_roots(state);
    let path = normalize_out_path(raw)?;
    let mut existing = path.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| "目录路径无效".to_string())?;
    }
    if !existing_path_in_roots(&roots, existing) {
        return Err("只能选择应用允许的音乐目录及其子目录".into());
    }
    if create {
        std::fs::create_dir_all(&path).map_err(|e| format!("无法创建目录：{e}"))?;
    } else if !path.is_dir() {
        return Err("目录不存在或不是文件夹".into());
    }
    let canon = std::fs::canonicalize(&path).map_err(|e| format!("无法访问目录：{e}"))?;
    if !canon.is_dir() {
        return Err("不是文件夹".into());
    }
    if !existing_path_in_roots(&roots, &canon) {
        return Err("目录超出允许的存储范围".into());
    }
    let probe = canon.join(format!(".bmusic-write-test-{}", new_id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
        }
        Err(e) => return Err(format!("目录没有写入权限：{e}")),
    }
    let as_str = canon.to_string_lossy().into_owned();
    state
        .store
        .update(&[("out_dir", Some(Value::from(as_str.clone())))])
        .map_err(|e| format!("保存目录设置失败：{e}"))?;
    state.set_out_dir(canon.clone());
    Ok(json!({
        "ok": true,
        "out_dir": as_str,
        "out_dir_host": host_path(&state.store, &as_str),
        "video_dir": canon.join("视频").to_string_lossy(),
    }))
}

/// 已存在的文件/目录必须经真实路径解析后仍位于允许的音乐根目录内。
pub fn is_allowed_existing_path(state: &AppState, path: &Path) -> bool {
    let roots = allowed_out_roots(state);
    existing_path_in_roots(&roots, path)
}

/// 文件类接口只允许操作允许目录内真实存在的普通文件：
/// 目录、符号链接以及真实路径落在根目录之外的路径一律拒绝。
pub fn is_allowed_existing_file(state: &AppState, path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    meta.file_type().is_file() && is_allowed_existing_path(state, path)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Task {
    #[serde(skip)]
    cancel: CancellationToken,
    pub id: String,
    pub bvid: String,
    pub part: u32,
    pub title: String,
    pub author: String,
    pub up_name: String,
    pub format: String,
    pub artist: String,
    pub album: String,
    pub custom_title: String,
    pub file_name: String,
    pub lossless: bool,
    pub has_cover: bool,
    pub cover_file: String,
    pub status: String,
    pub stage: String,
    pub percent: f64,
    pub note: String,
    pub quality: String,
    pub codec: String,
    pub error: String,
    pub path: String,
    pub size: u64,
    pub got: u64,
    pub total: u64,
    pub created: f64,
    pub vid_title: String,
    pub duration: u64,
    pub save_cover: bool,
    pub cover_url: String,
    pub template: String,
    pub subdir: String,
    pub tag_mode: String,
    pub auto_guess: bool,
}

impl Task {
    pub fn requeue(&mut self, status: &str) {
        self.cancel = CancellationToken::new();
        self.stage = "queue".into();
        self.status = status.into();
        self.error.clear();
        self.note.clear();
        self.percent = 0.;
        self.got = 0;
        self.total = 0;
    }
}

pub fn host_path(store: &Store, path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let prefix = std::env::var("BMUSIC_HOST_PATH")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            store
                .get("host_path")
                .and_then(|v| v.as_str().map(str::to_owned))
        })
        .unwrap_or_default();
    let prefix = prefix.trim_end_matches('/');
    if !prefix.is_empty() && path.starts_with("/music") {
        format!("{prefix}{}", &path["/music".len()..])
    } else {
        path.to_owned()
    }
}

pub fn task_json(task: &Task, store: &Store) -> Value {
    let mut value = serde_json::to_value(task).unwrap_or_else(|_| json!({}));
    if let Some(obj) = value.as_object_mut() {
        // 恢复任务所需的内部参数不通过网页接口返回。
        for key in ["cover_url", "template", "subdir", "tag_mode", "auto_guess"] {
            obj.remove(key);
        }
        obj.insert(
            "host_path".into(),
            Value::from(host_path(store, &task.path)),
        );
    }
    value
}

pub fn new_id() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{now}-{seq}-{}", std::process::id()).as_bytes());
    hex_lower(&digest[..16])
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct ItemReq {
    pub bvid: Option<String>,
    pub part: Option<u32>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub custom_title: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct DownloadReq {
    pub items: Vec<ItemReq>,
    pub save_video: bool,
    pub format: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub tag_mode: Option<String>,
    pub subdir: Option<String>,
    pub template: Option<String>,
    pub save_cover: Option<bool>,
    pub auto_guess: Option<bool>,
}

fn nonempty(value: Option<&String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn update_task(state: &AppState, id: &str, f: impl FnOnce(&mut Task)) {
    state.tasks.lock().unwrap().change(id, f);
}

// 订阅与读取快照共用队列锁，避免初次连接和断线恢复期间遗漏变更。
pub fn task_snapshot(
    state: &AppState,
    subscribe: bool,
) -> (Value, Option<tokio::sync::broadcast::Receiver<TaskEvent>>) {
    let (mut tasks, storage_error, receiver) = {
        let mut queue = state.tasks.lock().unwrap();
        let error = queue
            .flush()
            .err()
            .map(|_| "任务记录尚未保存，请检查数据库和磁盘空间");
        (
            queue.values().cloned().collect::<Vec<Task>>(),
            error,
            subscribe.then(|| queue.subscribe()),
        )
    };
    tasks.sort_by(|a, b| b.created.total_cmp(&a.created));
    let items: Vec<Value> = tasks.iter().map(|t| task_json(t, &state.store)).collect();
    let out_dir = state.out_dir();
    (
        json!({
            "items": items,
            "storage_error":storage_error,
            "out_dir": out_dir.to_string_lossy(),
            "out_dir_host": host_path(&state.store, &out_dir.to_string_lossy()),
        }),
        receiver,
    )
}

/// 校验并落盘命名设置，创建任务并提交后台队列。返回 (ids, naming)。
pub fn enqueue_download(
    state: &Arc<AppState>,
    req: DownloadReq,
) -> std::result::Result<(Vec<String>, Naming), String> {
    if req.items.len() > 500 {
        return Err("每批最多 500 个任务".into());
    }
    for item in &req.items {
        let bv = item.bvid.as_deref().unwrap_or("").trim();
        if bv.parse::<bpi_rs::ids::Bvid>().is_err() || item.part == Some(0) {
            return Err("BV 号或分 P 编号无效".into());
        }
        if item
            .cover_url
            .as_ref()
            .is_some_and(|s| s.trim().starts_with(['/', '~']) && !s.trim().starts_with("//"))
        {
            return Err("请填写封面网址，不能读取服务器本地路径".into());
        }
    }
    if req
        .items
        .iter()
        .all(|it| it.bvid.as_deref().unwrap_or("").trim().is_empty())
    {
        return Err("没有选中任何条目".to_owned());
    }
    let fmt = req
        .format
        .as_deref()
        .unwrap_or("auto")
        .trim()
        .to_ascii_lowercase();
    if fmt != "auto" && !convert::FORMATS.contains(&fmt.as_str()) {
        return Err(format!("不支持的格式: {fmt}"));
    }
    let mut naming = Naming::load(&state.store);
    let mut dirty = false;
    if let Some(mode) = req.tag_mode.as_deref()
        && matches!(mode, "auto" | "sq" | "hq" | "off")
        && naming.tag_mode != mode
    {
        naming.tag_mode = mode.to_owned();
        dirty = true;
    }
    if let Some(subdir) = req.subdir.as_deref()
        && matches!(subdir, "artist" | "none")
        && naming.subdir != subdir
    {
        naming.subdir = subdir.to_owned();
        dirty = true;
    }
    if let Some(template) = req.template.as_deref() {
        let template = template.trim();
        if !template.is_empty() && naming.template != template {
            naming.template = template.to_owned();
            dirty = true;
        }
    }
    if let Some(save_cover) = req.save_cover
        && naming.save_cover != save_cover
    {
        naming.save_cover = save_cover;
        dirty = true;
    }
    if let Some(auto_guess) = req.auto_guess
        && naming.auto_guess != auto_guess
    {
        naming.auto_guess = auto_guess;
        dirty = true;
    }
    if dirty {
        naming
            .save(&state.store)
            .map_err(|e| format!("保存设置失败：{e}"))?;
    }
    if state.store.get("format").as_ref().and_then(Value::as_str) != Some(&fmt) {
        state
            .store
            .update(&[("format", Some(json!(fmt)))])
            .map_err(|e| e.to_string())?;
    }

    let default_artist = req.artist.as_deref().unwrap_or("").trim().to_owned();
    let default_album = req.album.as_deref().unwrap_or("").trim().to_owned();
    let mut created = Vec::new();
    let mut batch = Vec::with_capacity(req.items.len());
    for item in req.items {
        let Some(bvid) = item
            .bvid
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        else {
            continue;
        };
        let id = new_id();
        let title = item
            .title
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(bvid)
            .to_owned();
        let author = item.author.as_deref().unwrap_or("").trim().to_owned();
        let artist = nonempty(item.artist.as_ref())
            .or_else(|| (!default_artist.is_empty()).then(|| default_artist.clone()))
            .unwrap_or_default();
        let album = nonempty(item.album.as_ref())
            .or_else(|| (!default_album.is_empty()).then(|| default_album.clone()))
            .unwrap_or_default();
        let part = item.part.filter(|p| *p > 0).unwrap_or(1);
        let task = Task {
            cancel: CancellationToken::new(),
            id: id.clone(),
            bvid: bvid.to_owned(),
            part,
            title,
            author: author.clone(),
            up_name: author,
            format: fmt.clone(),
            artist,
            album,
            custom_title: item.custom_title.as_deref().unwrap_or("").trim().to_owned(),
            file_name: String::new(),
            lossless: false,
            has_cover: false,
            cover_file: String::new(),
            status: "排队中".into(),
            stage: "queue".into(),
            percent: 0.0,
            note: String::new(),
            quality: String::new(),
            codec: String::new(),
            error: String::new(),
            path: String::new(),
            size: 0,
            got: 0,
            total: 0,
            created: now_secs(),
            vid_title: String::new(),
            duration: 0,
            save_cover: naming.save_cover,
            cover_url: item.cover_url.as_deref().unwrap_or("").trim().to_owned(),
            template: naming.template.clone(),
            subdir: naming.subdir.clone(),
            tag_mode: naming.tag_mode.clone(),
            auto_guess: naming.auto_guess,
        };
        created.push(id);
        if req.save_video {
            // 视频和音频各自持久化、重试和取消，视频失败不会丢失已完成的音频。
            let mut video = task.clone();
            video.id = new_id();
            video.cancel = CancellationToken::new();
            video.format = "mp4".into();
            video.auto_guess = false;
            video.created = now_secs();
            batch.push(task);
            created.push(video.id.clone());
            batch.push(video);
            continue;
        }
        batch.push(task);
    }
    state
        .tasks
        .lock()
        .unwrap()
        .commit(batch)
        .map_err(|e| format!("{e:#}"))?;
    for id in &created {
        tokio::spawn(run_task(state.clone(), id.clone()));
    }
    Ok((created, naming))
}

struct Outcome {
    duration: u64,
    path: PathBuf,
    file_name: String,
    title: String,
    artist: String,
    album: String,
    up_name: String,
    quality: String,
    codec: String,
    lossless: bool,
    has_cover: bool,
    cover_file: String,
    skipped: bool,
    skip_reason: &'static str,
    size: u64,
    vid_title: String,
}

pub fn control(state: &Arc<AppState>, id: &str, action: &str) -> Result<()> {
    let mut map = state.tasks.lock().unwrap();
    let mut task = map.get(id).cloned().context("任务不存在")?;
    match (action, task.stage.as_str()) {
        ("cancel", "queue" | "info" | "download" | "convert") => {
            let cancel = task.cancel.clone();
            task.status = "取消中".into();
            task.stage = "cancelling".into();
            map.commit(vec![task])?;
            cancel.cancel();
        }
        ("retry", "error" | "cancelled") => {
            task.requeue("排队中");
            map.commit(vec![task])?;
            tokio::spawn(run_task(state.clone(), id.to_owned()));
        }
        ("delete", "error" | "cancelled") => {
            map.remove_finished(id)?;
        }
        _ => anyhow::bail!("当前状态不能执行此操作"),
    }
    Ok(())
}

async fn run_task(state: Arc<AppState>, id: String) {
    let Some(task) = state
        .tasks
        .lock()
        .ok()
        .and_then(|map| map.get(&id).cloned())
    else {
        return;
    };
    let pstate = state.clone();
    let pid = id.clone();
    let progress = move |got: u64, total: u64| {
        let percent = if total > 0 {
            ((got as f64 / total as f64 * 1000.0).floor() / 10.0).min(100.0)
        } else {
            0.0
        };
        update_task(&pstate, &pid, |t| {
            if t.cancel.is_cancelled() {
                return;
            }
            t.status = if t.format == "mp4" {
                "下载视频"
            } else {
                "下载中"
            }
            .into();
            t.stage = "download".into();
            t.percent = percent;
            t.got = got;
            t.total = total;
        });
    };
    let run = async {
        let _permit = state.sem.acquire().await?;
        update_task(&state, &id, |t| {
            if t.cancel.is_cancelled() {
                return;
            }
            t.status = "解析中".into();
            t.stage = "info".into();
        });
        let work = tempfile::tempdir()?;
        if task.format == "mp4" {
            video::download(&state, &task, progress, work.path()).await
        } else {
            download_into(&state, &task, progress, work.path()).await
        }
    };
    let result = tokio::select! {
        biased;
        _=task.cancel.cancelled()=>{
            update_task(&state,&id,|t|{t.stage="cancelled".into();t.status="已取消".into();});
            return
        }
        result=run=>result
    };
    match result {
        Ok(outcome) => {
            update_task(&state, &id, |t| {
                t.status = if outcome.skipped {
                    "已存在"
                } else {
                    "完成"
                }
                .into();
                t.stage = "done".into();
                t.percent = 100.0;
                t.note = if outcome.skipped {
                    if outcome.skip_reason == "same_song" {
                        "同歌已在库里，保留原文件（音质不更低）"
                    } else {
                        "同视频同歌名，已在库里，没有重复下载"
                    }
                } else {
                    ""
                }
                .into();
                t.size = outcome.size;
                t.path = outcome.path.to_string_lossy().into_owned();
                if let Some(ext) = outcome.path.extension().and_then(|e| e.to_str()) {
                    t.format = ext.to_ascii_lowercase();
                }
                t.file_name = outcome.file_name.clone();
                t.artist = outcome.artist.clone();
                t.up_name = outcome.up_name.clone();
                t.author = outcome.up_name.clone();
                t.album = outcome.album.clone();
                t.title = outcome.title.clone();
                t.quality = outcome.quality.clone();
                t.codec = outcome.codec.clone();
                t.lossless = outcome.lossless;
                t.has_cover = outcome.has_cover;
                t.cover_file = outcome.cover_file.clone();
                t.vid_title = outcome.vid_title.clone();
                t.duration = outcome.duration;
                t.error = String::new();
            });
        }
        Err(error) => {
            let message: String = format!("{error:#}").chars().take(800).collect();
            update_task(&state, &id, |t| {
                t.status = "失败".into();
                t.stage = "error".into();
                t.error = message;
            });
        }
    }
}

fn current_year() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    // 公历换算，避免为取年份引入时间库。
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let year = y + i64::from(mp >= 10);
    year.to_string()
}

async fn fetch_cover(state: &AppState, url: &str) -> Option<Vec<u8>> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let bytes = state.media.image(url).await.ok()?.1;
    (bytes.len() >= 512).then_some(bytes)
}

fn unique_path(dir: &Path, base: &str) -> PathBuf {
    let first = dir.join(base);
    if !first.exists() {
        return first;
    }
    let path = Path::new(base);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| base.to_owned());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    for n in 2..10_000 {
        let candidate = dir.join(format!("{stem} ({n}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{base}.{}.part", now_secs() as u64))
}

#[path = "video.rs"]
mod video;

async fn download_into(
    state: &AppState,
    task: &Task,
    progress: impl Fn(u64, u64),
    work: &Path,
) -> Result<Outcome> {
    let fmt = task.format.to_ascii_lowercase();
    ensure!(
        fmt == "auto" || convert::FORMATS.contains(&fmt.as_str()),
        "格式应为 {:?}",
        convert::FORMATS
    );
    let bili = state.bili();
    let part = task.part.max(1);
    let (bv, _) = parse_target(&task.bvid, Some(part))?;
    let bvid = bv.as_str().to_owned();
    let view = bili.view(&bv).await?;
    let cid = select_cid(&view, part)?;
    let pages = &view.pages;

    let mut part_title = String::new();
    let mut part_dur = 0u64;
    if let Some(pg) = pages.iter().find(|p| p.page == part) {
        part_title = pg.part.trim().to_owned();
        part_dur = pg.duration;
    }
    let multi = pages.len() > 1;
    let mut vid_title = view.title.clone();
    if multi && !part_title.is_empty() {
        vid_title = format!("{} - P{part} {}", view.title, part_title);
    }

    let custom = task.custom_title.trim();
    let explicit_artist = task.artist.trim();
    let explicit_album = task.album.trim();
    let guessed_title = if task.auto_guess {
        naming::guess_title(if multi && !part_title.is_empty() {
            &part_title
        } else {
            &view.title
        })
    } else {
        String::new()
    };
    let guessed_artist = if task.auto_guess {
        naming::guess_artist(&view.title)
    } else {
        String::new()
    };

    // 联网查真实曲目信息（与 Python 版一样：人工指定齐全时不查）
    let mut meta_pick: Option<Value> = None;
    if task.auto_guess
        && (custom.is_empty() || explicit_artist.is_empty() || explicit_album.is_empty())
    {
        let q_text = if multi && !part_title.is_empty() && part > 0 {
            part_title.clone()
        } else {
            view.title.clone()
        };
        let seconds = if part_dur > 0 {
            part_dur
        } else {
            pages.iter().map(|p| p.duration).sum()
        };
        let query = Query {
            title: q_text,
            artist: String::new(),
            seconds,
            up: view.owner.name.clone(),
            context: view.title.clone(),
        };
        if let Ok(Ok(value)) =
            tokio::time::timeout(Duration::from_secs(25), lookup::lookup(query, false)).await
        {
            meta_pick = value["items"]
                .as_array()
                .and_then(|items| {
                    items
                        .iter()
                        .find(|c| c["score"].as_f64().unwrap_or(0.0) >= 100.0)
                })
                .cloned();
        }
    }

    let pick_text = |key: &str| -> String {
        meta_pick
            .as_ref()
            .and_then(|p| p[key].as_str())
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    let meta_title = pick_text("title");
    let meta_artist = pick_text("artist");
    let meta_album = pick_text("album");
    let meta_cover = pick_text("cover");

    let mut final_title = if !custom.is_empty() {
        custom.to_owned()
    } else if meta_pick.is_some() && !meta_title.is_empty() {
        meta_title
    } else if !guessed_title.is_empty() {
        guessed_title
    } else {
        vid_title.clone()
    };
    let final_artist = if !explicit_artist.is_empty() {
        explicit_artist.to_owned()
    } else if !meta_artist.is_empty() {
        meta_artist
    } else if !guessed_artist.is_empty() {
        guessed_artist
    } else {
        view.owner.name.clone()
    };
    let mut final_album = if !explicit_album.is_empty() {
        explicit_album.to_owned()
    } else if !meta_album.is_empty() {
        meta_album
    } else {
        String::new()
    };
    let mut cover_url = task.cover_url.trim().to_owned();
    if cover_url.is_empty() && !meta_cover.is_empty() {
        cover_url = meta_cover;
    }
    if final_album.trim().is_empty() {
        final_album = final_title.clone();
    }
    if final_title.trim().is_empty() {
        final_title = vid_title.clone();
    }

    let track: Track = bili.pick(&bv, cid, None).await?;
    let auto = fmt == "auto";
    let fmt = if auto {
        track.source_format().to_owned()
    } else {
        fmt
    };
    let real_lossless = track.lossless()
        && matches!(fmt.as_str(), "flac" | "wav" | "m4a")
        && (fmt != "m4a" || (auto && track.codecs.eq_ignore_ascii_case("alac")));
    update_task(state, &task.id, |t| {
        t.quality = track.quality();
        t.codec = track.codecs.clone();
    });
    let tag_on = naming::tag_enabled(&task.tag_mode);
    let named_lossless = naming::resolve_lossless(&task.tag_mode, real_lossless);
    let args = NameArgs {
        template: &task.template,
        artist: &final_artist,
        title: &final_title,
        album: &final_album,
        up: &view.owner.name,
        bvid: &bvid,
        part: Some(part),
        fmt: &fmt,
        lossless: named_lossless,
        tag_on,
    };
    let rel = naming::build_relpath(&task.subdir, &args);
    let rel_path = PathBuf::from(&rel);
    let out_dir = state.out_dir();
    let dest_dir = match rel_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => out_dir.join(parent),
        _ => out_dir.clone(),
    };
    let base = rel_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .context("无法生成文件名")?;
    prepare_output_dir(&out_dir, &dest_dir).await?;
    let direct = dest_dir.join(&base);
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    direct.hash(&mut hasher);
    let _output = state.outputs[hasher.finish() as usize % state.outputs.len()]
        .lock()
        .await;
    ensure!(!direct.is_symlink(), "输出文件不能是符号链接");

    // 去重：同视频同歌名，或不同视频的同一首歌（歌名 + 歌手完全一致）
    let mut upgrade = false;
    if tokio::fs::try_exists(&direct).await.unwrap_or(false) {
        let old = convert::read_meta(&direct).await;
        let old_title = old.get("title").map(|s| s.trim()).unwrap_or("");
        let old_artist = old.get("artist").map(|s| s.trim()).unwrap_or("");
        let comment = old.get("comment").map(String::as_str).unwrap_or("");
        let same_bv = comment.contains(&bvid);
        let same_video = same_bv
            && old_title == final_title.trim()
            && comment
                .split_once("?p=")
                .map(|(_, n)| {
                    n.split_whitespace().next().and_then(|v| v.parse().ok()) == Some(part)
                })
                .unwrap_or(part == 1);
        let same_song =
            !same_bv && old_title == final_title.trim() && old_artist == final_artist.trim();
        let new_br = track.bandwidth;
        let old_br = if let Some(rate) = comment
            .split_once("source_bps=")
            .and_then(|(_, v)| v.parse::<u64>().ok())
        {
            rate
        } else if same_song {
            convert::probe_bitrate(&direct).await
        } else {
            0
        };
        if (same_song || same_video)
            && new_br > 0
            && old_br > 0
            && (new_br as f64) > (old_br as f64) * 1.05
        {
            upgrade = true;
        }
        if !upgrade && (same_video || same_song) {
            let size = tokio::fs::metadata(&direct)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            let has_cover = convert::has_cover(&direct).await;
            return Ok(Outcome {
                duration: convert::probe_duration(&direct).await.round().max(0.) as u64,
                path: direct.clone(),
                file_name: base,
                title: final_title,
                artist: final_artist,
                album: final_album,
                up_name: view.owner.name.clone(),
                quality: track.quality(),
                codec: track.codecs.clone(),
                lossless: real_lossless,
                has_cover,
                cover_file: String::new(),
                skipped: true,
                skip_reason: if same_video {
                    "same_video"
                } else {
                    "same_song"
                },
                size,
                vid_title,
            });
        }
    }

    let dest = if upgrade {
        direct.clone()
    } else {
        unique_path(&dest_dir, &base)
    };
    let staged = tempfile::Builder::new()
        .prefix(".bmusic-")
        .suffix(&format!(".{fmt}"))
        .tempfile_in(&dest_dir)?;
    let work_dest = staged.path();

    // 下载音轨到任务独占的临时目录（硬链接自磁盘缓存）
    tokio::fs::create_dir_all(work).await?;
    let raw = work.join("audio.m4s");
    let scope = bili.scope.clone();
    let _ = state
        .media
        .download((&scope, &bvid, cid.get()), &track, &raw, progress)
        .await?;

    update_task(state, &task.id, |t| {
        if t.cancel.is_cancelled() {
            return;
        }
        t.status = "转码中".into();
        t.stage = "convert".into();
        t.percent = 0.0;
    });

    let cover_bytes = if !cover_url.is_empty() {
        fetch_cover(state, &cover_url).await
    } else if !view.pic.trim().is_empty() {
        fetch_cover(state, &view.pic).await
    } else {
        None
    };

    let year = current_year();
    let meta = vec![
        ("title".to_owned(), final_title.clone()),
        ("vid_title".to_owned(), vid_title.clone()),
        ("artist".to_owned(), final_artist.clone()),
        ("album".to_owned(), final_album.clone()),
        (
            "comment".to_owned(),
            format!(
                "https://www.bilibili.com/video/{bvid}?p={part} source_bps={}",
                track.bandwidth
            ),
        ),
        ("date".to_owned(), year),
    ];

    {
        let bitrate = state
            .store
            .get("bitrate")
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "320k".to_owned());
        let duration = convert::probe_duration(&raw).await;
        let seconds = if duration > 0.0 {
            duration
        } else {
            part_dur as f64
        };
        convert::transcode(
            &raw,
            work_dest,
            &fmt,
            cover_bytes.as_deref(),
            &meta,
            convert::AudioEncoding {
                bitrate: bitrate.trim(),
                copy_source: (fmt == "m4a" && track.codecs.starts_with("mp4a.40"))
                    || (auto && (fmt != "flac" || track.codecs.eq_ignore_ascii_case("flac"))),
            },
            |us| {
                if seconds > 0. && us > 0 {
                    let percent = ((us as f64 / 1000. / seconds).floor() / 10.).min(99.9);
                    update_task(state, &task.id, |t| {
                        if t.stage == "convert" {
                            t.percent = t.percent.max(percent);
                        }
                    });
                }
            },
        )
        .await?;
    }

    let has_cover = convert::has_cover(work_dest).await;
    let duration = convert::probe_duration(work_dest).await.round().max(0.) as u64;
    let size = staged.as_file().metadata()?.len();
    let mut cover_file = String::new();
    if task.save_cover
        && let Some(bytes) = &cover_bytes
        && let Ok(path) = convert::write_cover_file(bytes, &dest_dir).await
    {
        cover_file = path.to_string_lossy().into_owned();
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o644))?;
    }
    // 提交后不再 await，避免已落盘却被标为取消。
    if upgrade {
        staged.persist(&dest)?;
    } else {
        staged.persist_noclobber(&dest)?;
    }
    let file_name = if upgrade {
        base
    } else {
        dest.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    Ok(Outcome {
        duration,
        path: dest,
        file_name,
        title: final_title,
        artist: final_artist,
        album: final_album,
        up_name: view.owner.name.clone(),
        quality: track.quality(),
        codec: track.codecs.clone(),
        lossless: real_lossless,
        has_cover,
        cover_file,
        skipped: false,
        skip_reason: "",
        size,
        vid_title,
    })
}

pub fn inside(root: &Path, path: &Path) -> bool {
    matches!((root.canonicalize(),path.canonicalize()),(Ok(base),Ok(p)) if p.starts_with(&base))
}

/// 先逐级确认目标子目录位于 root 内且路径上没有符号链接，再创建缺失目录。
/// 不能先 create_dir_all 再校验，否则符号链接可能借创建动作把目录带到根目录外。
pub(super) async fn prepare_output_dir(root: &Path, dest: &Path) -> Result<()> {
    if tokio::fs::symlink_metadata(root).await.is_err() {
        tokio::fs::create_dir_all(root)
            .await
            .map_err(|e| anyhow::anyhow!("无法创建下载目录：{e}"))?;
    }
    let root_real = std::fs::canonicalize(root).context("下载目录不可用")?;
    ensure!(root_real.is_dir(), "下载目录不是文件夹");
    let rel = dest
        .strip_prefix(root)
        .or_else(|_| dest.strip_prefix(&root_real))
        .map_err(|_| anyhow::anyhow!("输出目录超出音乐目录"))?;
    let mut current = root_real.clone();
    for component in rel.components() {
        match component {
            Component::CurDir => continue,
            Component::Normal(name) => current.push(name),
            _ => anyhow::bail!("输出目录超出音乐目录"),
        }
        match tokio::fs::symlink_metadata(&current).await {
            Ok(meta) => {
                ensure!(
                    meta.file_type().is_dir() && !meta.file_type().is_symlink(),
                    "输出目录不能经过符号链接"
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tokio::fs::create_dir(&current)
                    .await
                    .map_err(|e| anyhow::anyhow!("无法创建目录：{e}"))?;
            }
            Err(err) => return Err(err.into()),
        }
    }
    ensure!(inside(root, &current), "输出目录超出音乐目录");
    Ok(())
}
fn strip_dup(name: &str) -> String {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_owned());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let re = Regex::new(r"\s*\(\d+\)$").unwrap();
    format!("{}{}", re.replace(&stem, ""), ext)
}

fn abs(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_owned())
        }
    })
}

/// 改写标签 + 按当前命名规则改名 + 换封面。tid 为空时作用于 path 指向的任意文件。
pub async fn apply_retag(
    state: &AppState,
    tid: &str,
    artist: &str,
    title: &str,
    album: &str,
    cover_url: &str,
    path_override: &str,
) -> std::result::Result<Value, String> {
    let tid = tid.trim();
    let _edit = state.edits.lock().await;
    let mut task = if tid.is_empty() {
        None
    } else {
        state
            .tasks
            .lock()
            .ok()
            .and_then(|map| map.get(tid).cloned())
    };
    if task.as_ref().is_some_and(|t| t.format == "mp4") {
        return Err("视频不支持编辑歌曲标签".into());
    }
    let mut path = if !path_override.trim().is_empty() {
        PathBuf::from(path_override.trim())
    } else {
        task.as_ref()
            .map(|t| PathBuf::from(&t.path))
            .unwrap_or_default()
    };
    if path.as_os_str().is_empty() || !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Err("文件不存在".into());
    }
    if !is_allowed_existing_file(state, &path) || path.is_symlink() {
        return Err("文件不在音乐目录内".into());
    }
    if let Some(t) = task.as_mut() {
        t.path = path.to_string_lossy().into_owned();
    }
    let old = convert::read_meta(&path).await;
    let pick = |given: &str, fallbacks: &[&str]| -> String {
        let given = given.trim();
        if !given.is_empty() {
            return given.to_owned();
        }
        for value in fallbacks {
            let value = value.trim();
            if !value.is_empty() {
                return value.to_owned();
            }
        }
        String::new()
    };
    let old_artist = old.get("artist").map(String::as_str).unwrap_or("");
    let old_title = old.get("title").map(String::as_str).unwrap_or("");
    let old_album = old.get("album").map(String::as_str).unwrap_or("");
    let (t_artist, t_title, t_album, t_author) = task
        .as_ref()
        .map(|t| {
            (
                t.artist.as_str(),
                t.title.as_str(),
                t.album.as_str(),
                t.author.as_str(),
            )
        })
        .unwrap_or(("", "", "", ""));
    let artist = pick(artist, &[t_artist, old_artist, t_author]);
    let title = pick(title, &[t_title, old_title]);
    let album = pick(album, &[t_album, old_album, &title]);

    let mut cover_bytes: Option<Vec<u8>> = None;
    let cu = cover_url.trim();
    if !cu.is_empty() {
        cover_bytes = {
            match state.media.image(cu).await {
                Ok((_, bytes)) => Some(bytes),
                Err(e) => return Err(format!("封面获取失败：{e}")),
            }
        };
        if cover_bytes.as_ref().is_some_and(|b| b.len() < 512) {
            return Err("封面文件太小，不像图片".into());
        }
    }

    let meta = vec![
        ("title".to_owned(), title.clone()),
        ("artist".to_owned(), artist.clone()),
        ("album".to_owned(), album.clone()),
    ];
    let naming = Naming::load(&state.store);
    let fmt = path
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "mp3".to_owned());
    let lossless =
        naming::resolve_lossless(&naming.tag_mode, task.as_ref().is_some_and(|t| t.lossless));
    let args = NameArgs {
        template: &naming.template,
        artist: &artist,
        title: &title,
        album: &album,
        up: t_author,
        bvid: task.as_ref().map(|t| t.bvid.as_str()).unwrap_or(""),
        part: task.as_ref().map(|t| t.part).filter(|p| *p > 0),
        fmt: &fmt,
        lossless,
        tag_on: naming::tag_enabled(&naming.tag_mode),
    };
    let rel = naming::build_relpath(&naming.subdir, &args);
    let rel_path = PathBuf::from(&rel);
    let out_dir = state.out_dir();
    let dest_dir = match rel_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => out_dir.join(parent),
        _ => out_dir.clone(),
    };
    let new_base = rel_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| rel.clone());
    prepare_output_dir(&out_dir, &dest_dir)
        .await
        .map_err(|e| format!("{e:#}"))?;
    convert::retag(&path, &meta, cover_bytes.as_deref())
        .await
        .map_err(|e| format!("改写标签失败：{e}"))?;
    let old_path = path.clone();
    let old_dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let target = dest_dir.join(&new_base);
    let old_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let same = abs(&target) == abs(&path)
        || (abs(&dest_dir) == abs(&old_dir) && strip_dup(&old_name) == new_base);
    if !same {
        let newpath = unique_path(&dest_dir, &new_base);
        tokio::fs::rename(&path, &newpath)
            .await
            .map_err(|e| format!("改名失败：{e}"))?;
        path = newpath;
    }

    let mut cover_file = task
        .as_ref()
        .map(|t| t.cover_file.clone())
        .unwrap_or_default();
    if naming.save_cover {
        let cb = match &cover_bytes {
            Some(bytes) => Some(bytes.clone()),
            None => {
                if convert::has_cover(&path).await {
                    convert::extract_cover(&path).await
                } else {
                    None
                }
            }
        };
        if let Some(bytes) = cb
            && let Some(dir) = path.parent()
            && let Ok(written) = convert::write_cover_file(&bytes, dir).await
        {
            cover_file = written.to_string_lossy().into_owned();
        }
    }
    let has_cover = convert::has_cover(&path).await;
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(t) = task.as_mut() {
        t.path = path.to_string_lossy().into_owned();
        t.file_name = file_name.clone();
        t.title = title.clone();
        t.artist = artist.clone();
        t.album = album.clone();
        t.has_cover = has_cover;
        t.cover_file = cover_file.clone();
        t.size = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(t.size);
        state
            .tasks
            .lock()
            .unwrap()
            .retag(&old_path, t)
            .map_err(|e| format!("{e:#}"))?;
        Ok(json!({"ok": true, "task": task_json(t, &state.store)}))
    } else {
        Ok(json!({
            "ok": true,
            "task": {
                "path": path.to_string_lossy(), "file_name": file_name,
                "title": title, "artist": artist, "album": album,
            }
        }))
    }
}

async fn best_candidate(title: &str, seconds: u64, up: &str) -> Option<Value> {
    if title.trim().is_empty() {
        return None;
    }
    let query = Query {
        title: title.trim().to_owned(),
        artist: String::new(),
        seconds,
        up: up.to_owned(),
        context: String::new(),
    };
    let value = lookup::lookup(query, false).await.ok()?;
    value["items"]
        .as_array()
        .and_then(|items| items.first())
        .cloned()
}

fn need_score(candidate: &Value) -> f64 {
    let title = candidate["title"].as_str().unwrap_or("");
    let normalized = crate::ranking::normalize(title);
    if normalized.chars().count() >= 3 {
        100.0
    } else {
        150.0
    }
}

async fn collect_audio_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 6 {
        return;
    }
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let Ok(kind) = entry.file_type().await else {
            continue;
        };
        if kind.is_dir() {
            if entry.file_name() == ".bmusic-tmp" {
                continue;
            }
            Box::pin(collect_audio_files(&path, out, depth + 1)).await;
        } else if kind.is_file() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(
                ext.as_str(),
                "mp3" | "flac" | "m4a" | "wav" | "aac" | "opus" | "ogg"
            ) {
                out.push(path);
            }
        }
    }
}

pub async fn autorename(state: &AppState, ids: &[String], apply: bool, scan: bool) -> Value {
    let snaps: Vec<Task> = if ids.is_empty() {
        state
            .tasks
            .lock()
            .map(|map| {
                let mut tasks: Vec<Task> = map
                    .values()
                    .filter(|t| t.stage == "done" && !t.path.is_empty())
                    .cloned()
                    .collect();
                tasks.sort_by(|a, b| b.created.total_cmp(&a.created));
                tasks
            })
            .unwrap_or_default()
    } else {
        let map = state.tasks.lock().ok();
        ids.iter()
            .filter_map(|id| map.as_ref().and_then(|m| m.get(id).cloned()))
            .collect()
    };
    let mut out = Vec::new();
    for t in snaps {
        if t.format == "mp4" {
            continue;
        }
        if t.path.is_empty()
            || Path::new(&t.path).is_symlink()
            || !is_allowed_existing_file(state, Path::new(&t.path))
            || !tokio::fs::try_exists(&t.path).await.unwrap_or(false)
        {
            continue;
        }
        let dur = convert::probe_duration(Path::new(&t.path))
            .await
            .round()
            .max(0.0) as u64;
        let title = if !t.vid_title.trim().is_empty() {
            t.vid_title.trim()
        } else {
            t.title.trim()
        };
        let Some(best) = best_candidate(title, dur, &t.author).await else {
            out.push(json!({"id": t.id, "ok": false, "error": "没查到"}));
            continue;
        };
        let score = best["score"].as_f64().unwrap_or(0.0);
        if score < need_score(&best) {
            out.push(json!({
                "id": t.id, "ok": false,
                "error": format!("匹配度低（{score}），跳过"),
                "cand": best,
            }));
            continue;
        }
        let mut row = json!({"id": t.id, "ok": true, "cand": best, "old": t.file_name});
        if apply {
            let res = apply_retag(
                state,
                &t.id,
                best["artist"].as_str().unwrap_or(""),
                best["title"].as_str().unwrap_or(""),
                best["album"].as_str().unwrap_or(""),
                best["cover"].as_str().unwrap_or(""),
                "",
            )
            .await;
            match res {
                Ok(value) => {
                    row["ok"] = json!(true);
                    row["new"] = value["task"]["file_name"].clone();
                }
                Err(error) => {
                    row["ok"] = json!(false);
                    row["error"] = json!(error);
                }
            }
        }
        out.push(row);
    }

    if scan {
        let known: std::collections::HashSet<PathBuf> = state
            .tasks
            .lock()
            .map(|map| {
                map.values()
                    .filter(|t| !t.path.is_empty())
                    .map(|t| abs(Path::new(&t.path)))
                    .collect()
            })
            .unwrap_or_default();
        let mut files = Vec::new();
        let out_dir = state.out_dir();
        collect_audio_files(&out_dir, &mut files, 0).await;
        for fp in files {
            if known.contains(&abs(&fp)) {
                continue;
            }
            if fp.is_symlink() || !is_allowed_existing_file(state, &fp) {
                continue;
            }
            let Some(fn_name) = fp.file_name().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            let dur = convert::probe_duration(&fp).await.round().max(0.0) as u64;
            let Some(best) = best_candidate(&fn_name, dur, "").await else {
                continue;
            };
            let score = best["score"].as_f64().unwrap_or(0.0);
            if score < need_score(&best) {
                continue;
            }
            let mut row = json!({
                "id": "", "ok": true, "cand": best, "old": fn_name,
                "path": fp.to_string_lossy(), "scanned": true,
            });
            if apply {
                let res = apply_retag(
                    state,
                    "",
                    best["artist"].as_str().unwrap_or(""),
                    best["title"].as_str().unwrap_or(""),
                    best["album"].as_str().unwrap_or(""),
                    best["cover"].as_str().unwrap_or(""),
                    &fp.to_string_lossy(),
                )
                .await;
                match res {
                    Ok(value) => {
                        row["ok"] = json!(true);
                        row["new"] = value["task"]["file_name"].clone();
                    }
                    Err(error) => {
                        row["ok"] = json!(false);
                        row["error"] = json!(error);
                    }
                }
            }
            out.push(row);
        }
    }

    json!({"ok": true, "applied": apply, "total": out.len(), "items": out})
}

/// 命令行下载一个目标：复用与 Web 完全相同的排队、下载、转码流水线。
/// 进度打印到 stderr，完成后返回任务快照（与 /api/tasks 里的条目同构）。
pub async fn cli_download(
    state: &Arc<AppState>,
    target: &str,
    part: Option<u32>,
    format: &str,
) -> std::result::Result<Value, String> {
    let (bvid, page) = crate::web::extract_bvid(state, target).await?;
    let req = DownloadReq {
        save_video: false,
        items: vec![ItemReq {
            bvid: Some(bvid),
            part: Some(part.or(page).unwrap_or(1)),
            title: None,
            author: None,
            artist: None,
            album: None,
            custom_title: None,
            cover_url: None,
        }],
        format: Some(format.to_owned()),
        artist: None,
        album: None,
        tag_mode: None,
        subdir: None,
        template: None,
        save_cover: None,
        auto_guess: None,
    };
    let (ids, _) = enqueue_download(state, req)?;
    let id = ids
        .into_iter()
        .next()
        .ok_or_else(|| "未能创建任务".to_owned())?;
    let mut last = String::new();
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (stage, percent, status, line, snapshot) = {
            let Ok(map) = state.tasks.lock() else {
                return Err("任务状态不可用".into());
            };
            let Some(t) = map.get(&id) else {
                return Err("任务记录丢失".into());
            };
            (
                t.stage.clone(),
                t.percent,
                t.status.clone(),
                format!("{} {:.1}%", t.status, t.percent),
                task_json(t, &state.store),
            )
        };
        if line != last {
            eprint!("\r{status} {percent:>5.1}%   ");
            last = line;
        }
        if stage == "done" {
            eprintln!();
            return Ok(snapshot);
        }
        if stage == "error" {
            eprintln!();
            let error = snapshot["error"].as_str().unwrap_or("下载失败").to_owned();
            return Err(error);
        }
    }
}

#[cfg(test)]
mod security_tests {
    use super::*;

    #[tokio::test]
    async fn output_dir_creation_refuses_symlink_escape() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();
        let dest = root.path().join("escape").join("nested");
        let err = prepare_output_dir(root.path(), &dest).await.unwrap_err();
        assert!(format!("{err:#}").contains("符号链接"));
        assert!(!outside.path().join("nested").exists());
    }

    #[tokio::test]
    async fn output_dir_creation_handles_nested_directories() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("artist").join("album");
        prepare_output_dir(root.path(), &dest).await.unwrap();
        assert!(dest.is_dir());
        assert!(inside(root.path(), &dest));
    }

    #[test]
    fn env_roots_accept_authorized_colon_list_and_reject_invalid_paths() {
        let base = tempfile::tempdir().unwrap();
        let first = base.path().join("music");
        let second = base.path().join("authorized");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let raw = format!(
            "{}:{}:relative/dir:{}",
            first.display(),
            second.display(),
            first.join("..").display()
        );
        let mut roots = Vec::new();
        append_env_roots(&mut roots, &raw);
        assert_eq!(roots.len(), 2);
        assert!(roots.contains(&std::fs::canonicalize(&first).unwrap()));
        assert!(roots.contains(&std::fs::canonicalize(&second).unwrap()));
    }
}
