//! Web 任务队列。所有变更与内存映射共用一把锁，SQLite 先提交再确认用户操作。
//! 每个任务一条记录，恢复所需的请求参数与执行状态一起保存，取消令牌仅驻留内存。
use crate::tasks::Task;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    ops::Deref,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::broadcast;

struct Database {
    conn: Connection,
    // 一个数据库只允许一个调度器，防止多个 Web 进程重复领取同一条任务。
    _owner: File,
}

impl Database {
    fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut name = path.as_os_str().to_owned();
        name.push(".lock");
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let owner = options.open(name)?;
        owner
            .try_lock()
            .context("任务数据库正由另一个服务使用，请指定独立的 BMUSIC_DB")?;
        // 控制新文件的权限，不改变已有文件的权限。
        drop(options.open(path)?);
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_millis(800))?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(matches!(version, 0 | 1), "不支持的任务数据库版本 {version}");
        if version == 0 {
            let count:i64=conn.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'",[],|row|row.get(0))?;
            ensure!(count == 0, "BMUSIC_DB 指向了其他数据库，拒绝修改");
            conn.execute_batch("BEGIN IMMEDIATE;
                CREATE TABLE tasks (
                    id TEXT PRIMARY KEY NOT NULL,
                    snapshot TEXT NOT NULL CHECK(json_valid(snapshot)),
                    stage TEXT GENERATED ALWAYS AS (json_extract(snapshot, '$.stage')) VIRTUAL NOT NULL,
                    created REAL GENERATED ALWAYS AS (json_extract(snapshot, '$.created')) VIRTUAL NOT NULL,
                    updated INTEGER NOT NULL DEFAULT (unixepoch()),
                    CHECK(id=json_extract(snapshot,'$.id'))
                );
                PRAGMA user_version=1;
                COMMIT;")?;
        }
        let _: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
        conn.execute_batch("PRAGMA synchronous=FULL;")?;
        Ok(Self {
            conn,
            _owner: owner,
        })
    }

    fn read(&self) -> Result<Vec<Task>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id,snapshot FROM tasks ORDER BY created,id")?;
        let mut rows = stmt.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let data: String = row.get(1)?;
            let task: Task =
                serde_json::from_str(&data).with_context(|| format!("任务 {id} 记录无法解析"))?;
            ensure!(task.id == id, "任务 ID 不匹配");
            result.push(task);
        }
        Ok(result)
    }

    fn save<'a>(&self, tasks: impl IntoIterator<Item = &'a Task>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO tasks(id,snapshot) VALUES (?1,?2)
                ON CONFLICT(id) DO UPDATE SET snapshot=excluded.snapshot,updated=unixepoch()",
            )?;
            for task in tasks {
                stmt.execute(params![task.id, serde_json::to_string(task)?])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[derive(Clone)]
pub enum TaskEvent {
    Upsert(Arc<[Task]>),
    Progress {
        id: String,
        percent: f64,
        got: u64,
        total: u64,
    },
    Reset,
}

#[derive(Default)]
pub struct TaskQueue {
    items: HashMap<String, Task>,
    db: Option<Database>,
    dirty: HashSet<String>,
    events: Option<broadcast::Sender<TaskEvent>>,
    last_tick: HashMap<String, Instant>,
}

// 只暴露只读访问。必须通过下面的操作修改记录，以免漏写 SQLite。
impl Deref for TaskQueue {
    type Target = HashMap<String, Task>;
    fn deref(&self) -> &Self::Target {
        &self.items
    }
}

impl TaskQueue {
    pub fn open(path: &Path) -> Result<(Self, Vec<String>)> {
        let db = Database::open(path)
            .with_context(|| format!("打开任务数据库失败 {}", path.display()))?;
        let mut items = HashMap::new();
        let mut pending = Vec::new();
        let mut changed = Vec::new();
        for mut task in db.read()? {
            match task.stage.as_str() {
                "queue" | "info" | "download" | "convert" => {
                    task.requeue("等待恢复");
                    pending.push(task.id.clone());
                    changed.push(task.id.clone());
                }
                "cancelling" => {
                    task.stage = "cancelled".into();
                    task.status = "已取消".into();
                    changed.push(task.id.clone());
                }
                "done" | "error" | "cancelled" => (),
                other => anyhow::bail!("未知任务状态 {other}，请检查程序版本"),
            }
            items.insert(task.id.clone(), task);
        }
        if !changed.is_empty() {
            db.save(changed.iter().map(|id| &items[id]))?;
        }
        Ok((
            Self {
                items,
                db: Some(db),
                ..Self::default()
            },
            pending,
        ))
    }

    pub fn subscribe(&mut self) -> broadcast::Receiver<TaskEvent> {
        self.events
            .get_or_insert_with(|| broadcast::channel(128).0)
            .subscribe()
    }

    fn publish(&self, build: impl FnOnce() -> TaskEvent) {
        if let Some(tx) = &self.events
            && tx.receiver_count() > 0
        {
            let _ = tx.send(build());
        }
    }

    // 入队、取消和重试的请求只有在事务成功后才能返回成功。
    pub fn commit(&mut self, changed: Vec<Task>) -> Result<()> {
        if let Some(db) = &self.db {
            db.save(&changed).context("写入任务数据库失败")?;
        }
        self.publish(|| TaskEvent::Upsert(changed.as_slice().into()));
        for t in changed {
            self.last_tick.remove(&t.id);
            self.dirty.remove(&t.id);
            self.items.insert(t.id.clone(), t);
        }
        Ok(())
    }

    // 转码和改名的文件操作可能已经完成。临时写入失败时保留内存中的最新状态，
    // 在下一次更新或重新同步时重试，并通过 API 报告持久化故障。
    pub fn flush(&mut self) -> Result<()> {
        if !self.dirty.is_empty()
            && let Some(db) = &self.db
        {
            db.save(self.dirty.iter().filter_map(|id| self.items.get(id)))?;
            self.dirty.clear();
        }
        Ok(())
    }

    pub fn change(&mut self, id: &str, update: impl FnOnce(&mut Task)) {
        let Some(t) = self.items.get_mut(id) else {
            return;
        };
        let old_stage = t.stage.clone();
        let old_percent = t.percent;
        update(t);
        let tick = old_stage == t.stage && matches!(t.stage.as_str(), "download" | "convert");
        let finished = t.stage == "download" && t.total > 0 && t.got >= t.total;
        let checkpoint = !tick || (old_percent / 10.) as u8 != (t.percent / 10.) as u8;
        // 阶段变化和下载结束立即通知，其余进度每个任务最多每 200ms 一次。
        if !tick {
            self.last_tick.remove(id);
            self.publish(|| TaskEvent::Upsert(Arc::new([self.items[id].clone()])));
        } else if finished
            || self
                .last_tick
                .get(id)
                .is_none_or(|last| last.elapsed() >= Duration::from_millis(200))
        {
            self.last_tick.insert(id.to_owned(), Instant::now());
            self.publish(|| {
                let task = &self.items[id];
                TaskEvent::Progress {
                    id: id.into(),
                    percent: task.percent,
                    got: task.got,
                    total: task.total,
                }
            });
        }
        // 断点由 .part 实际长度决定，不逐个网络包写数据库。
        if self.db.is_some() && checkpoint {
            self.dirty.insert(id.into());
            if let Err(e) = self.flush() {
                eprintln!("任务状态待写入 SQLite: {e:#}");
                self.publish(|| TaskEvent::Reset);
            }
        }
    }

    pub fn retag(&mut self, old_path: &Path, edited: &Task) -> Result<()> {
        let mut changed = Vec::new();
        for t in self
            .items
            .values_mut()
            .filter(|v| v.stage == "done" && Path::new(&v.path) == old_path)
        {
            t.path.clone_from(&edited.path);
            t.file_name.clone_from(&edited.file_name);
            t.artist.clone_from(&edited.artist);
            t.title.clone_from(&edited.title);
            t.album.clone_from(&edited.album);
            t.size = edited.size;
            t.has_cover = edited.has_cover;
            t.cover_file.clone_from(&edited.cover_file);
            changed.push(t.clone());
            if self.db.is_some() {
                self.dirty.insert(t.id.clone());
            }
        }
        if let Err(e) = self.flush() {
            self.publish(|| TaskEvent::Reset);
            return Err(e).context("文件已改名，任务记录尚未保存");
        }
        self.publish(|| TaskEvent::Upsert(changed.into()));
        Ok(())
    }

    pub fn clear_finished(&mut self) -> Result<()> {
        self.clear(false)
    }

    pub fn clear(&mut self, failed_only: bool) -> Result<()> {
        self.flush()?;
        if let Some(db) = &self.db {
            db.conn.execute(
                "DELETE FROM tasks WHERE stage IN ('error','cancelled') OR (stage='done' AND NOT ?1)",
                [failed_only],
            )?;
        }
        self.items.retain(|_, t| {
            !matches!(t.stage.as_str(), "error" | "cancelled") && (failed_only || t.stage != "done")
        });
        self.publish(|| TaskEvent::Reset);
        Ok(())
    }

    /// 删除单条失败或已取消的任务记录；不触碰磁盘上的任何音频文件。
    pub fn remove_finished(&mut self, id: &str) -> Result<()> {
        self.flush()?;
        let Some(task) = self.items.get(id) else {
            anyhow::bail!("任务不存在");
        };
        ensure!(
            matches!(task.stage.as_str(), "error" | "cancelled"),
            "只能删除下载失败或已取消的记录"
        );
        if let Some(db) = &self.db {
            let changed = db
                .conn
                .execute("DELETE FROM tasks WHERE id=?1", params![id])?;
            ensure!(changed == 1, "任务记录删除失败");
        }
        self.dirty.remove(id);
        self.last_tick.remove(id);
        self.items.remove(id);
        self.publish(|| TaskEvent::Reset);
        Ok(())
    }
}
