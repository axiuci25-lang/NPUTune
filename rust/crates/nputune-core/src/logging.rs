//! 运行日志：JSONL 追加写入 data_dir/logs/nputune.jsonl，超过 5MB 轮转为 .1

use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct JsonlLogger {
    dir: PathBuf,
    max_bytes: u64,
}

impl JsonlLogger {
    pub fn new(data_dir: &Path) -> Self {
        let dir = data_dir.join("logs");
        let _ = fs::create_dir_all(&dir);
        Self { dir, max_bytes: 5 * 1024 * 1024 }
    }

    pub fn log_path(&self) -> PathBuf {
        self.dir.join("nputune.jsonl")
    }

    pub fn append(&self, value: &Value) {
        let path = self.log_path();
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() > self.max_bytes {
                let old = self.dir.join("nputune.1.jsonl");
                let _ = fs::remove_file(&old);
                let _ = fs::rename(&path, &old);
            }
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
            if let Ok(line) = serde_json::to_string(value) {
                let _ = writeln!(f, "{}", line);
            }
        }
    }

    /// 读取末尾最多 max_lines 行（用于面板里查看近期日志）
    pub fn tail(&self, max_lines: usize) -> Vec<String> {
        let path = self.log_path();
        let Ok(s) = fs::read_to_string(path) else {
            return Vec::new();
        };
        let lines: Vec<&str> = s.lines().collect();
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].iter().map(|s| s.to_string()).collect()
    }
}
