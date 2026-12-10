//! 最小 MCP stdio 握手探针。
//!
//! 设置页的「测试」按钮需要回答一个问题：这台机器上这条 MCP 通道到底通不通？
//! 平台没有公开的令牌校验接口，Cookie 是否过期只能靠"能不能把 server 正常拉起来并握手"来间接体现，
//! 所以我们自己做一次真实的 JSON-RPC 握手：
//!
//! 1. 起子进程（`npx -y mcp-lanhu` 这类）
//! 2. 发 `initialize`
//! 3. 发 `notifications/initialized` + `tools/list`
//!
//! 只握手、不调用任何业务工具，对平台侧没有副作用，也不会消耗设计稿配额。
//! 握手成功说明：Node/npx 在、包能下载、server 能启动、协议版本对得上。

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"forge-doctor","version":"0.1.0"}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
const LIST: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;

/// 握手成功后的信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub server_name: String,
    pub server_version: String,
    pub tools: Vec<String>,
}

/// Windows 上 `npx` 实际是 `npx.cmd`，直接 Command::new("npx") 会找不到。
pub fn npx_program() -> &'static str {
    if cfg!(windows) {
        "npx.cmd"
    } else {
        "npx"
    }
}

fn write_line(child: &mut Child, s: &str) -> Result<(), String> {
    let stdin = child
        .stdin
        .as_mut()
        .ok_or_else(|| "无法写入 MCP 子进程（stdin 已关闭）".to_string())?;
    stdin
        .write_all(s.as_bytes())
        .and_then(|_| stdin.write_all(b"\n"))
        .and_then(|_| stdin.flush())
        .map_err(|e| format!("向 MCP 子进程写入失败：{}", e))
}

/// 等到 `id == want` 的那条响应。中间夹带的日志/通知（没有 id）直接跳过。
fn read_reply(rx: &Receiver<String>, deadline: Instant, want: i64) -> Result<serde_json::Value, String> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("MCP 服务器没有在超时时间内响应（首次运行要下载依赖，可以重试一次）".to_string());
        }
        match rx.recv_timeout(left) {
            Ok(line) => {
                let v: serde_json::Value = match serde_json::from_str(&line) {
                    Ok(v) => v,
                    // 非 JSON 输出（打包器的提示、版本横幅等）不是错误，跳过
                    Err(_) => continue,
                };
                if v.get("id").and_then(|i| i.as_i64()) == Some(want) {
                    return Ok(v);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err("MCP 服务器没有在超时时间内响应（首次运行要下载依赖，可以重试一次）".to_string())
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err("MCP 服务器提前退出了".to_string())
            }
        }
    }
}

/// 从 initialize 的 result 里取 serverInfo。
fn parse_server_info(v: &serde_json::Value) -> (String, String) {
    let info = v.get("result").and_then(|r| r.get("serverInfo"));
    let name = info
        .and_then(|i| i.get("name"))
        .and_then(|s| s.as_str())
        .unwrap_or("unknown")
        .to_string();
    let version = info
        .and_then(|i| i.get("version"))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    (name, version)
}

/// 从 tools/list 的 result 里取工具名。
fn parse_tools(v: &serde_json::Value) -> Vec<String> {
    v.get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|t| t.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.get("name").and_then(|n| n.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// 从 JSON-RPC 错误里取一句人能看懂的话。
fn error_text(v: &serde_json::Value) -> Option<String> {
    let err = v.get("error")?;
    let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("未知错误");
    let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
    Some(format!("{}（code {}）", msg, code))
}

/// 起进程 → 握手 → 拿工具列表。超时或失败都会顺手把子进程收掉，不留僵尸。
pub fn probe(
    program: &str,
    args: &[String],
    envs: &[(String, String)],
    timeout: Duration,
) -> Result<Probe, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "无法启动 {}：{}（这条通道要 Node.js / npx，先确认已安装）",
            program, e
        )
    })?;

    let stdout = child.stdout.take().ok_or("拿不到 MCP 子进程的输出")?;
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    // stderr 单独收一路：server 崩了的时候，原因通常只在 stderr 里
    let err_buf = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    if let Some(se) = stderr {
        let buf = err_buf.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(se).lines().map_while(Result::ok) {
                let mut g = buf.lock().unwrap();
                g.push_str(&line);
                g.push('\n');
                if g.len() > 4000 {
                    let keep: String = g.chars().rev().take(2000).collect::<Vec<_>>().into_iter().rev().collect();
                    *g = keep;
                }
            }
        });
    }

    let deadline = Instant::now() + timeout;
    let result = (|| -> Result<Probe, String> {
        write_line(&mut child, INIT)?;
        let init = read_reply(&rx, deadline, 1)?;
        if let Some(e) = error_text(&init) {
            return Err(format!("MCP 初始化被拒绝：{}", e));
        }
        let (server_name, server_version) = parse_server_info(&init);

        write_line(&mut child, INITIALIZED)?;
        write_line(&mut child, LIST)?;
        let list = read_reply(&rx, deadline, 2)?;
        if let Some(e) = error_text(&list) {
            return Err(format!("MCP 拒绝列出工具：{}", e));
        }

        Ok(Probe {
            server_name,
            server_version,
            tools: parse_tools(&list),
        })
    })();

    let _ = child.kill();
    let _ = child.wait();

    result.map_err(|e| {
        let tail = err_buf.lock().map(|g| g.clone()).unwrap_or_default();
        let tail = tail.trim();
        if tail.is_empty() {
            e
        } else {
            format!("{}\n服务器输出：{}", e, tail)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 用 sh 假扮一个 MCP server：读完 initialize 回一条，再读完两行回工具列表。
    /// 不依赖网络、不依赖 Node，握手逻辑本身可以确定性验证。
    fn fake_server_script(tools: &str) -> String {
        format!(
            r#"read a
printf '%s\n' '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":"2024-11-05","serverInfo":{{"name":"fake-srv","version":"9.9.9"}},"capabilities":{{}}}}}}'
read b
read c
printf '%s\n' '{{"jsonrpc":"2.0","id":2,"result":{{"tools":{}}}}}'
"#,
            tools
        )
    }

    #[test]
    fn handshake_returns_server_info_and_tools() {
        let script = fake_server_script(r#"[{"name":"alpha"},{"name":"beta"}]"#);
        let p = probe(
            "sh",
            &["-c".to_string(), script],
            &[],
            Duration::from_secs(10),
        )
        .expect("假服务器应该握手成功");
        assert_eq!(p.server_name, "fake-srv");
        assert_eq!(p.server_version, "9.9.9");
        assert_eq!(p.tools, vec!["alpha", "beta"]);
    }

    #[test]
    fn handshake_survives_noise_lines_before_reply() {
        // 真实 server 会往 stdout 打版本横幅之类的东西，不能被当成协议错误
        let script = r#"read a
printf '%s\n' 'booting mcp-lanhu 2.0.2'
printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"serverInfo":{"name":"noisy","version":"1"}}}'
read b
read c
printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"tools":[]}}'
"#;
        let p = probe(
            "sh",
            &["-c".to_string(), script.to_string()],
            &[],
            Duration::from_secs(10),
        )
        .expect("夹带日志也要能握手");
        assert_eq!(p.server_name, "noisy");
        assert!(p.tools.is_empty());
    }

    #[test]
    fn init_error_is_reported_with_message() {
        let script = r#"read a
printf '%s\n' '{"jsonrpc":"2.0","id":1,"error":{"code":-32600,"message":"Invalid request"}}'
"#;
        let err = probe(
            "sh",
            &["-c".to_string(), script.to_string()],
            &[],
            Duration::from_secs(10),
        )
        .expect_err("初始化被拒必须报错");
        assert!(err.contains("Invalid request"), "错误信息要透出服务端原话: {}", err);
    }

    #[test]
    fn silent_server_times_out_instead_of_hanging() {
        // 只读不回：不能让整个设置页卡死
        let script = "read a\nsleep 30\n";
        let started = Instant::now();
        let err = probe(
            "sh",
            &["-c".to_string(), script.to_string()],
            &[],
            Duration::from_millis(600),
        )
        .expect_err("不回话应当超时");
        assert!(started.elapsed() < Duration::from_secs(5), "超时后要立刻返回");
        assert!(err.contains("超时时间"), "{}", err);
    }

    #[test]
    fn missing_program_reports_install_hint() {
        let err = probe(
            "definitely-not-a-real-binary-xyz",
            &[],
            &[],
            Duration::from_secs(2),
        )
        .expect_err("不存在的程序要报错");
        assert!(err.contains("Node.js"), "要提示装 Node.js: {}", err);
    }
}
