use chrono::Local;
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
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
    /// 这条日志属于哪个项目。只用于按项目过滤，不发给前端。
    #[serde(skip)]
    pub project: Option<PathBuf>,
}

/// 内存日志环 + 落盘。容量上限 500 条。
///
/// 日志有两份落盘：
/// - 应用日志目录的 `forge-YYYY-MM-DD.log`（全局，排障用）
/// - 当前项目 `.forge/logs/forge-YYYY-MM-DD.log`（跟着项目走，永久保留）
///
/// 项目日志永远不自动清理；只有用户在「日志」页手动清空当前项目时才会删。
pub struct Logger {
    entries: Mutex<Vec<LogEntry>>,
    seq: Mutex<u64>,
    dir: Mutex<Option<PathBuf>>,
    project: Mutex<Option<PathBuf>>,
    max: usize,
}

impl Logger {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
            seq: Mutex::new(0),
            dir: Mutex::new(None),
            project: Mutex::new(None),
            max: 500,
        }
    }

    pub fn set_dir(&self, dir: PathBuf) {
        let _ = fs::create_dir_all(&dir);
        *self.dir.lock().unwrap() = Some(dir);
    }

    /// 切换日志归属的项目。切项目 / 启动恢复项目 / 移除当前项目时调用。
    pub fn set_project(&self, project: Option<PathBuf>) {
        let project = project.map(|p| p.canonicalize().unwrap_or(p));
        if let Some(dir) = project.as_ref() {
            let _ = fs::create_dir_all(dir.join(".forge/logs"));
            crate::generator::ensure_forge_ignored(dir);
        }
        *self.project.lock().unwrap() = project;
    }

    fn write_line(dir: &Path, entry: &LogEntry) {
        let _ = fs::create_dir_all(dir);
        let day = entry
            .time
            .get(..10)
            .filter(|d| d.chars().all(|c| c.is_ascii_digit() || c == '-'))
            .map(|d| d.to_string())
            .unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());
        let file = dir.join(format!("forge-{}.log", day));
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(
                f,
                "[{}] [{}] [{}] {}",
                entry.time, entry.level, entry.scope, entry.message
            );
        }
    }

    pub fn log(&self, level: &str, scope: &str, message: &str) {
        let project = self.project.lock().unwrap().clone();
        self.emit(project, level, scope, message);
    }

    /// 记到指定项目：长任务在跑的过程中用户可能切走项目，
    /// 收尾日志必须仍然落在发起时的项目，而不是当前选中的项目。
    pub fn log_for(&self, project: &Path, level: &str, scope: &str, message: &str) {
        let project = Some(project.canonicalize().unwrap_or_else(|_| project.to_path_buf()));
        if let Some(p) = project.as_ref() {
            crate::generator::ensure_forge_ignored(p);
        }
        self.emit(project, level, scope, message);
    }

    fn emit(&self, project: Option<PathBuf>, level: &str, scope: &str, message: &str) {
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
            project: project.clone(),
        };

        if let Ok(mut entries) = self.entries.lock() {
            entries.push(entry.clone());
            if entries.len() > self.max {
                let drain_count = entries.len() - self.max;
                entries.drain(0..drain_count);
            }
        }

        // 落盘：全局一份，项目一份
        if let Some(dir) = self.dir.lock().unwrap().as_ref() {
            Self::write_line(dir, &entry);
        }
        if let Some(project) = project.as_ref() {
            Self::write_line(&project.join(".forge/logs"), &entry);
        }

        // 打印到控制台，便于调试
        println!("[{}] [{}] {}", entry.level, entry.scope, entry.message);
    }

    /// 内存日志，最新在前。`project` 有值时只看该项目的日志。
    pub fn list(&self, limit: usize, project: Option<&Path>) -> Vec<LogEntry> {
        let want = project.map(|p| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
        let entries = self.entries.lock().unwrap();
        entries
            .iter()
            .rev()
            .filter(|e| match want.as_ref() {
                Some(p) => e.project.as_deref() == Some(p.as_path()),
                None => true,
            })
            .take(limit)
            .cloned()
            .collect()
    }

    /// 清空内存日志。
    ///
    /// `project` 有值时只清这个项目：内存里的项目条目 + `.forge/logs/forge-*.log`，
    /// 不动全局日志，也绝不碰项目里的其他文件。
    pub fn clear(&self, project: Option<&Path>) {
        let want = project.map(|p| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
        if let Ok(mut entries) = self.entries.lock() {
            match want.as_ref() {
                Some(p) => entries.retain(|e| e.project.as_deref() != Some(p.as_path())),
                None => entries.clear(),
            }
        }
        let Some(p) = want.as_ref() else { return };
        let log_dir = p.join(".forge/logs");
        let Ok(rd) = fs::read_dir(&log_dir) else { return };
        for ent in rd.flatten() {
            let name = ent.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("forge-") && name.ends_with(".log") {
                let _ = fs::remove_file(ent.path());
            }
        }
    }

    /// 按级别与时间范围过滤日志（纯函数，便于前端筛选与离线测试）。
    pub fn filter_entries(
        entries: Vec<LogEntry>,
        level: Option<&str>,
        since: Option<&str>,
        until: Option<&str>,
    ) -> Vec<LogEntry> {
        let level = level.map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty() && s != "ALL");
        let since = since.map(str::trim).filter(|s| !s.is_empty());
        let until = until.map(str::trim).filter(|s| !s.is_empty());
        entries
            .into_iter()
            .filter(|e| {
                if let Some(lv) = level.as_ref() {
                    if e.level.to_ascii_uppercase() != *lv {
                        return false;
                    }
                }
                if let Some(s) = since {
                    let n = s.len().min(e.time.len());
                    let head = e.time.get(..n).unwrap_or(e.time.as_str());
                    if head < s {
                        return false;
                    }
                }
                if let Some(u) = until {
                    let n = u.len().min(e.time.len());
                    // 只给日期时包含当天整天
                    let ok = if u.len() == 10 && e.time.len() >= 10 {
                        e.time.get(..10).unwrap_or("") <= u
                    } else {
                        e.time.get(..n).unwrap_or(e.time.as_str()) <= u
                    };
                    if !ok {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    /// 从落盘日志读取历史（最新在前）。
    ///
    /// 有项目时读 `<项目>/.forge/logs/` 下所有日志文件（按日期倒序），
    /// 没项目时读应用日志目录。只读 `forge-*.log`，不会扫描别的文件。
    pub fn read_disk(&self, app: &tauri::AppHandle, limit: usize, project: Option<&Path>) -> Vec<LogEntry> {
        let dir = match project {
            Some(p) => p.canonicalize().unwrap_or_else(|_| p.to_path_buf()).join(".forge/logs"),
            None => match app.path().app_log_dir() {
                Ok(d) => d,
                Err(_) => return vec![],
            },
        };
        let mut out = Self::read_project_dir(&dir, limit);
        for (i, e) in out.iter_mut().enumerate() {
            e.id = (i + 1) as u64;
        }
        out
    }

    /// 读某个项目已经落盘的全部日志（最新在前），供测试与调用方复用。
    pub fn read_project_dir(dir: &Path, limit: usize) -> Vec<LogEntry> {
        let rd = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => return vec![],
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                name.starts_with("forge-") && name.ends_with(".log")
            })
            .collect();
        files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
        let mut out = Vec::new();
        for file in files {
            if let Ok(content) = fs::read_to_string(&file) {
                for line in content.lines().rev() {
                    if let Some(e) = parse_line(line) {
                        out.push(e);
                        if out.len() >= limit {
                            return out;
                        }
                    }
                }
            }
        }
        out
    }
}

/// 解析一行 `[time] [level] [scope] message`。
fn parse_line(line: &str) -> Option<LogEntry> {
    let rest = line.strip_prefix('[')?;
    let (time, rest) = rest.split_once(']')?;
    let rest = rest.trim_start().strip_prefix('[')?;
    let (level, rest) = rest.split_once(']')?;
    let rest = rest.trim_start().strip_prefix('[')?;
    let (scope, message) = rest.split_once(']')?;
    Some(LogEntry {
        id: 0,
        time: time.to_string(),
        level: level.to_string(),
        scope: scope.to_string(),
        message: message.trim().to_string(),
        project: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_log_line() {
        let e = parse_line("[2026-12-11 09:30:00] [INFO] [chat] 对话完成").unwrap();
        assert_eq!(e.time, "2026-12-11 09:30:00");
        assert_eq!(e.level, "INFO");
        assert_eq!(e.scope, "chat");
        assert_eq!(e.message, "对话完成");
        assert!(parse_line("随便一行").is_none());
    }

    #[test]
    fn project_logs_stay_in_their_own_project() {
        let root = std::env::temp_dir().join(format!("forge-log-proj-{}", uuid::Uuid::new_v4()));
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let logger = Logger::new();
        logger.log_for(&a, "INFO", "chat", "A 项目");
        logger.log_for(&b, "INFO", "chat", "B 项目");
        // 内存按项目过滤
        let mem_a = logger.list(10, Some(&a));
        assert_eq!(mem_a.len(), 1);
        assert_eq!(mem_a[0].message, "A 项目");
        // 落盘也各归各的
        let disk_a = Logger::read_project_dir(&a.join(".forge/logs"), 10);
        assert_eq!(disk_a.len(), 1);
        assert_eq!(disk_a[0].message, "A 项目");
        let disk_b = Logger::read_project_dir(&b.join(".forge/logs"), 10);
        assert_eq!(disk_b.len(), 1);
        assert_eq!(disk_b[0].message, "B 项目");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn filters_logs_by_level_and_time_range() {
        let mk = |id, time: &str, level: &str, msg: &str| LogEntry {
            id,
            time: time.into(),
            level: level.into(),
            scope: "app".into(),
            message: msg.into(),
            project: None,
        };
        let entries = vec![
            mk(1, "2026-12-17 23:59:59", "INFO", "old"),
            mk(2, "2026-12-18 08:00:00", "WARN", "warn1"),
            mk(3, "2026-12-18 09:00:00", "ERROR", "err1"),
            mk(4, "2026-12-19 10:00:00", "INFO", "future"),
        ];
        let warn = Logger::filter_entries(entries.clone(), Some("warn"), None, None);
        assert_eq!(warn.len(), 1);
        assert_eq!(warn[0].message, "warn1");
        let day = Logger::filter_entries(entries.clone(), None, Some("2026-12-18"), Some("2026-12-18"));
        assert_eq!(day.len(), 2);
        assert_eq!(day[0].message, "warn1");
        let since = Logger::filter_entries(entries, Some("error"), Some("2026-12-18 08:30:00"), None);
        assert_eq!(since.len(), 1);
        assert_eq!(since[0].message, "err1");
    }

    #[test]
    fn disk_entries_are_newest_first_and_stop_at_limit() {
        let dir = std::env::temp_dir().join(format!("forge-log-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let today = Local::now().format("%Y-%m-%d");
        fs::write(
            dir.join(format!("forge-{}.log", today)),
            "[2026-12-11 09:00:00] [INFO] [a] 第一条\n[2026-12-11 09:00:01] [INFO] [a] 第二条\n",
        )
        .unwrap();
        // 直接调用内部读取逻辑：造一个不依赖 AppHandle 的小包装
        let out = Logger::read_project_dir(&dir, 2);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].message, "第二条");
        assert_eq!(out[1].message, "第一条");
        let _ = fs::remove_dir_all(dir);
    }
}
