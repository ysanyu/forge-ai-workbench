use chrono::Local;
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: u64,
    pub time: String,
    pub level: String,
    pub scope: String,
    pub message: String,
}

/// 内存日志环 + 落盘。容量上限 500 条。
pub struct Logger {
    entries: Mutex<Vec<LogEntry>>,
    seq: Mutex<u64>,
    dir: Mutex<Option<PathBuf>>,
    max: usize,
}

impl Logger {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
            seq: Mutex::new(0),
            dir: Mutex::new(None),
            max: 500,
        }
    }

    pub fn set_dir(&self, dir: PathBuf) {
        let _ = fs::create_dir_all(&dir);
        *self.dir.lock().unwrap() = Some(dir);
    }

    pub fn log(&self, level: &str, scope: &str, message: &str) {
        let mut seq = self.seq.lock().unwrap();
        *seq += 1;
        let id = *seq;
        drop(seq);

        let entry = LogEntry {
            id,
            time: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            level: level.to_string(),
            scope: scope.to_string(),
            message: message.to_string(),
        };

        if let Ok(mut entries) = self.entries.lock() {
            entries.push(entry.clone());
            if entries.len() > self.max {
                let drain_count = entries.len() - self.max;
                entries.drain(0..drain_count);
            }
        }

        // 落盘
        if let Some(dir) = self.dir.lock().unwrap().as_ref() {
            let file = dir.join(format!("forge-{}.log", Local::now().format("%Y-%m-%d")));
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(file) {
                let _ = writeln!(
                    f,
                    "[{}] [{}] [{}] {}",
                    entry.time, entry.level, entry.scope, entry.message
                );
            }
        }

        // 打印到控制台，便于调试
        println!("[{}] [{}] {}", entry.level, entry.scope, entry.message);
    }

    pub fn list(&self, limit: usize) -> Vec<LogEntry> {
        let entries = self.entries.lock().unwrap();
        let len = entries.len();
        let start = len.saturating_sub(limit);
        entries[start..].to_vec()
    }

    pub fn clear(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }

    /// 从应用数据目录读取历史落盘日志（最近 N 条）。
    pub fn read_disk(&self, app: &tauri::AppHandle, limit: usize) -> Vec<LogEntry> {
        let dir = match app.path().app_log_dir() {
            Ok(d) => d,
            Err(_) => return vec![],
        };
        let today = Local::now().format("%Y-%m-%d");
        let file = dir.join(format!("forge-{}.log", today));
        let content = match fs::read_to_string(file) {
            Ok(c) => c,
            Err(_) => return vec![],
        };
        let mut out: Vec<LogEntry> = Vec::new();
        let mut id = 0u64;
        for line in content.lines() {
            // 格式: [time] [level] [scope] message
            let rest = line.strip_prefix('[').unwrap_or(line);
            if let Some(t_end) = rest.find(']') {
                let time = &rest[..t_end];
                let rest2 = &rest[t_end + 1..];
                let rest2 = rest2.trim_start();
                let rest2 = rest2.strip_prefix('[').unwrap_or(rest2);
                if let Some(l_end) = rest2.find(']') {
                    let level = &rest2[..l_end];
                    let rest3 = &rest2[l_end + 1..];
                    let rest3 = rest3.trim_start();
                    let rest3 = rest3.strip_prefix('[').unwrap_or(rest3);
                    if let Some(s_end) = rest3.find(']') {
                        let scope = &rest3[..s_end];
                        let message = rest3[s_end + 1..].trim();
                        id += 1;
                        out.push(LogEntry {
                            id,
                            time: time.to_string(),
                            level: level.to_string(),
                            scope: scope.to_string(),
                            message: message.to_string(),
                        });
                    }
                }
            }
        }
        let len = out.len();
        let start = len.saturating_sub(limit);
        out[start..].to_vec()
    }
}
