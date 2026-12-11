//! 对话历史：按项目持久化到 `<项目>/.forge/chat/history.jsonl`。
//!
//! 一行一条消息（JSONL），只存对话本身，不存 Claude 的思考流式增量：
//! - 用户消息：text + 截图附件（只记文件名与项目内路径，不落 base64）
//! - Claude 消息：最终正文、思考过程、工具名
//!
//! 读取时会把截图从 `.forge/paste/` 读回来补成 dataUrl，供前端直接显示。
//! 文件只追加、不自动清理；清空是用户在界面上显式操作。

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::Local;
use serde_json::{Map, Value};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 单次加载上限：够翻很久历史，又不至于一进项目就卡住。
pub const MAX_LOAD: usize = 400;
/// 历史里单张截图的回读上限，超过就不还原缩略图（避免把内存撑爆）。
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
/// 追加写串行化：对话结束与用户消息可能前后脚写，避免两行交错。
static APPEND_LOCK: Mutex<()> = Mutex::new(());

pub fn chat_dir(project: &Path) -> PathBuf {
    project.join(".forge/chat")
}

pub fn history_file(project: &Path) -> PathBuf {
    chat_dir(project).join("history.jsonl")
}

/// 读历史（旧的在前）。文件不存在 / 某行坏掉都只跳过，不阻塞项目打开。
pub fn load(project: &Path, limit: usize) -> Vec<Value> {
    let file = history_file(project);
    let Ok(f) = fs::File::open(&file) else {
        return vec![];
    };
    let mut msgs: Vec<Value> = Vec::new();
    for line in BufReader::new(f).lines().filter_map(Result::ok) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(mut v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let role = v.get("role").and_then(|r| r.as_str()).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        fill_image_previews(project, &mut v);
        msgs.push(v);
    }
    let limit = limit.clamp(1, MAX_LOAD);
    if msgs.len() > limit {
        msgs.drain(0..msgs.len() - limit);
    }
    msgs
}

/// 追加一条消息。写盘前做一次白名单清洗：
/// 不认识的字段（前端临时状态、dataUrl）一律不落盘。
pub fn append(project: &Path, message: &Value) -> Result<(), String> {
    let msg = sanitize(project, message);
    let Some(obj) = msg.as_object() else {
        return Err("对话历史格式不对：消息必须是对象".to_string());
    };
    if obj.is_empty() {
        return Ok(());
    }
    let dir = chat_dir(project);
    // 历史会进项目目录，老项目可能没有 `.forge/` 这条忽略规则
    crate::generator::ensure_forge_ignored(project);
    fs::create_dir_all(&dir).map_err(|e| format!("创建对话历史目录失败: {}（{}）", e, dir.display()))?;
    let line = serde_json::to_string(&msg).map_err(|e| format!("序列化对话历史失败: {}", e))?;
    let _guard = APPEND_LOCK.lock().map_err(|_| "对话历史写入锁异常".to_string())?;
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(history_file(project))
        .map_err(|e| format!("写入对话历史失败: {}（项目目录可能没有写权限）", e))?;
    writeln!(f, "{}", line).map_err(|e| format!("写入对话历史失败: {}", e))?;
    Ok(())
}

/// 清空历史文件。只删 `.forge/chat/history.jsonl`，不碰项目里的其他东西。
pub fn clear(project: &Path) -> Result<(), String> {
    let file = history_file(project);
    match fs::remove_file(&file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("清空对话历史失败: {}", e)),
    }
}

fn sanitize(project: &Path, message: &Value) -> Value {
    let Some(src) = message.as_object() else {
        return Value::Null;
    };
    let role = src.get("role").and_then(|v| v.as_str()).unwrap_or("");
    if role != "user" && role != "assistant" {
        return Value::Null;
    }
    let mut out = Map::new();
    out.insert("role".into(), Value::String(role.to_string()));
    out.insert(
        "ts".into(),
        src.get("ts")
            .and_then(|v| v.as_str())
            .map(|s| Value::String(s.to_string()))
            .unwrap_or_else(|| Value::String(Local::now().to_rfc3339())),
    );
    for key in ["text", "thinking"] {
        if let Some(s) = src.get(key).and_then(|v| v.as_str()) {
            if !s.is_empty() {
                out.insert(key.into(), Value::String(s.to_string()));
            }
        }
    }
    if let Some(tools) = src.get("tools").and_then(|v| v.as_array()) {
        // 前端发 {name}，历史里也可能只有字符串；两种都收
        let tools: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                t.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| t.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
            })
            .map(Value::String)
            .collect();
        if !tools.is_empty() {
            out.insert("tools".into(), Value::Array(tools));
        }
    }
    if let Some(images) = src.get("images").and_then(|v| v.as_array()) {
        let root = project.canonicalize().unwrap_or_else(|_| project.to_path_buf());
        let images: Vec<Value> = images
            .iter()
            .filter_map(|im| {
                let o = im.as_object()?;
                let mut m = Map::new();
                if let Some(n) = o.get("name").and_then(|v| v.as_str()) {
                    m.insert("name".into(), Value::String(n.to_string()));
                }
                // 只记项目内的绝对路径；dataUrl 太大且能从文件还原，不落盘。
                // macOS 的 /var 与 /private/var 是同一目录，比较前统一 canonicalize。
                if let Some(p) = o.get("path").and_then(|v| v.as_str()) {
                    let raw = PathBuf::from(p);
                    if raw.is_absolute() {
                        let canon = raw.canonicalize().ok();
                        let inside = match canon.as_ref() {
                            Some(c) => c.starts_with(&root),
                            None => raw.starts_with(project),
                        };
                        if inside {
                            let stored = canon.unwrap_or(raw);
                            m.insert(
                                "path".into(),
                                Value::String(stored.to_string_lossy().to_string()),
                            );
                        }
                    }
                }
                if m.is_empty() {
                    None
                } else {
                    Some(Value::Object(m))
                }
            })
            .collect();
        if !images.is_empty() {
            out.insert("images".into(), Value::Array(images));
        }
    }
    Value::Object(out)
}

/// 把历史里的截图路径还原成前端能直接渲染的 dataUrl。
/// 只允许读项目 `.forge/paste/` 内的文件，且限制大小。
fn fill_image_previews(project: &Path, msg: &mut Value) {
    let Some(images) = msg.get_mut("images").and_then(|v| v.as_array_mut()) else {
        return;
    };
    let paste = project.join(".forge/paste");
    let Ok(paste) = paste.canonicalize() else { return };
    for im in images.iter_mut() {
        let Some(obj) = im.as_object_mut() else { continue };
        if obj.contains_key("dataUrl") {
            continue;
        }
        let Some(p) = obj.get("path").and_then(|v| v.as_str()) else { continue };
        let Ok(file) = Path::new(p).canonicalize() else { continue };
        if !file.starts_with(&paste) {
            continue;
        }
        let Ok(meta) = fs::metadata(&file) else { continue };
        if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else { continue };
        let mime = match file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            _ => "image/png",
        };
        obj.insert(
            "dataUrl".into(),
            Value::String(format!("data:{};base64,{}", mime, STANDARD.encode(bytes))),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_project() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forge-chat-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join(".forge/paste")).unwrap();
        dir
    }

    #[test]
    fn appends_and_loads_in_order() {
        let dir = tmp_project();
        append(
            &dir,
            &serde_json::json!({"role":"user","text":"你好","pending":true,"images":[]}),
        )
        .unwrap();
        append(
            &dir,
            &serde_json::json!({
                "role":"assistant","text":"在的","thinking":"先想一下",
                "tools":["Read".to_string()],"textShown":"在的","chatDone":true
            }),
        )
        .unwrap();
        let msgs = load(&dir, 100);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["text"], "你好");
        assert_eq!(msgs[1]["thinking"], "先想一下");
        assert_eq!(msgs[1]["tools"][0], "Read");
        // 前端临时状态不落盘
        assert!(msgs[0].get("pending").is_none());
        assert!(msgs[1].get("textShown").is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn image_data_url_is_stripped_and_restored_from_paste() {
        use crate::chat_history;
        let dir = tmp_project();
        let paste = dir.join(".forge/paste");
        let img = paste.join("paste-1.png");
        // 1x1 png
        let bytes = STANDARD
            .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
            .unwrap();
        fs::write(&img, bytes).unwrap();
        append(
            &dir,
            &serde_json::json!({
                "role":"user","text":"看图","images":[{"name":"a.png","path":img.to_string_lossy(),"dataUrl":"data:image/png;base64,AAAA"}]
            }),
        )
        .unwrap();
        let raw = fs::read_to_string(chat_history::history_file(&dir)).unwrap();
        assert!(!raw.contains("data:image/png;base64,AAAA"), "dataUrl 不应落盘");
        let msgs = load(&dir, 10);
        let url = msgs[0]["images"][0]["dataUrl"].as_str().unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(url.len() > 60);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn paths_outside_project_are_dropped() {
        let dir = tmp_project();
        append(
            &dir,
            &serde_json::json!({"role":"user","text":"x","images":[{"name":"secret","path":"/etc/passwd"}]}),
        )
        .unwrap();
        let raw = fs::read_to_string(history_file(&dir)).unwrap();
        assert!(!raw.contains("/etc/passwd"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn limit_keeps_latest_messages() {
        let dir = tmp_project();
        for i in 0..6 {
            append(&dir, &serde_json::json!({"role":"user","text":format!("m{}", i)})).unwrap();
        }
        let msgs = load(&dir, 2);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["text"], "m4");
        assert_eq!(msgs[1]["text"], "m5");
        let _ = fs::remove_dir_all(dir);
    }
}
