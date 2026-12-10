use std::path::PathBuf;

/// 全局应用状态：产物根目录 + 当前激活项目。
/// 状态实际以配置文件为准，此结构体作为 Tauri managed state 占位。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct AppState {
    pub output_root: Option<PathBuf>,
    pub active_project: Option<String>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            output_root: None,
            active_project: None,
        }
    }
}
