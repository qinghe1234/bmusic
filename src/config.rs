//! config.json 读写，位置规则与 Python 版 bili.config_path 一致：
//! BMUSIC_CONFIG > 可执行文件同目录/config.json（若可写） > ~/.config/bmusic/config.json

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde_json::{Map, Value};

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn writable_dir(dir: &Path) -> bool {
    tempfile::NamedTempFile::new_in(dir).is_ok()
}

pub fn default_path() -> PathBuf {
    if let Ok(p) = std::env::var("BMUSIC_CONFIG")
        && !p.trim().is_empty()
    {
        return PathBuf::from(p);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && (dir.join("config.json").exists() || writable_dir(dir))
    {
        return dir.join("config.json");
    }
    home().join(".config").join("bmusic").join("config.json")
}

pub fn task_db_path() -> PathBuf {
    if let Ok(path) = std::env::var("BMUSIC_DB")
        && !path.trim().is_empty()
    {
        return expand_tilde(path.trim());
    }
    if let Ok(path) = std::env::var("BMUSIC_CONFIG")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path).with_file_name("tasks.sqlite3");
    }
    home().join(".local/share/bmusic/tasks.sqlite3")
}

pub struct Store {
    pub path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Map<String, Value> {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default()
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.load().get(key).cloned()
    }

    fn save(&self, map: &Map<String, Value>) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("无法创建配置目录 {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(&Value::Object(map.clone()))?;
        use std::io::Write;
        let mut tmp =
            tempfile::NamedTempFile::new_in(self.path.parent().unwrap_or(Path::new(".")))?;
        tmp.write_all(text.as_bytes())?;
        tmp.persist(&self.path)
            .with_context(|| format!("无法保存配置 {}", self.path.display()))?;
        Ok(())
    }

    /// updates 中 Some 写入、None 删除。
    pub fn update(&self, updates: &[(&str, Option<Value>)]) -> Result<()> {
        static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = WRITER.lock().unwrap();
        let mut map = self.load();
        for (key, value) in updates {
            match value {
                Some(v) => {
                    map.insert((*key).to_owned(), v.clone());
                }
                None => {
                    map.remove(*key);
                }
            }
        }
        self.save(&map)
    }
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return home();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home().join(rest);
    }
    PathBuf::from(raw)
}

/// 与 Python configured_sessdata 一致：环境变量优先，其次 config.json。
pub fn configured_sessdata(store: &Store) -> String {
    if let Ok(value) = std::env::var("BILI_SESSDATA")
        && !value.trim().is_empty()
    {
        return value.trim().to_owned();
    }
    store
        .get("sessdata")
        .and_then(|v| v.as_str().map(|s| s.trim().to_owned()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_and_remove_keys_preserves_others() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("cfg/config.json"));
        store
            .update(&[
                ("template", Some(Value::from("{title}"))),
                ("obsolete", Some(Value::from(1))),
            ])
            .unwrap();
        store
            .update(&[("obsolete", None), ("sessdata", Some(Value::from("abc")))])
            .unwrap();
        let map = store.load();
        assert_eq!(map.get("template").unwrap(), "{title}");
        assert!(map.get("obsolete").is_none());
        assert_eq!(map.get("sessdata").unwrap(), "abc");
    }
}
