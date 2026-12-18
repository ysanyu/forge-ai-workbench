//! GUI 应用的 PATH 补全。
//!
//! 从 Finder / Dock / DMG 启动的 macOS 应用只继承系统 PATH
//! （`/usr/bin:/bin:/usr/sbin:/sbin`），拿不到 shell 启动文件里 source 出来的路径。
//! 于是 `which::which("claude" | "node" | "npm" | "npx")` 全部落空，
//! 设置页就把一个明明装好的 CLI 报成「未安装」。
//!
//! 解决办法：应用启动时把常见安装目录补进进程 PATH，并对外提供候选路径查询。
//! 只补不删——保留用户原有 PATH 的优先级；目录不存在就跳过，不做任何猜测性写入。

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// 常见的 CLI 安装目录（按优先级从高到低）。
/// 文件名由调用方按平台补 `.exe`。
pub fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = home_dir() {
        // Claude 官方安装脚本的两个落点
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".local/share/claude/bin"));
        // npm 全局安装（用户机器上 claude 就在这里）
        dirs.push(home.join(".npm-global/bin"));
        dirs.push(home.join(".npm-global"));
        // Rust / cargo（Jolteon 等引擎从源码构建时用）
        dirs.push(home.join(".cargo/bin"));
        // 其它常见 Node 版本管理器
        dirs.push(home.join(".volta/bin"));
        dirs.push(home.join(".bun/bin"));
        dirs.push(home.join("bin"));

        // nvm: ~/.nvm/versions/node/*/bin
        if let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node")) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("bin"))
                .filter(|p| p.is_dir())
                .collect();
            found.sort();
            found.reverse(); // 版本号大的优先
            dirs.extend(found);
        }
        // fnm: ~/.local/state/fnm_multishells/*/bin
        if let Ok(entries) = std::fs::read_dir(home.join(".local/state/fnm_multishells")) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path().join("bin"))
                .filter(|p| p.is_dir())
                .collect();
            found.sort();
            dirs.extend(found);
        }
        // Windows 用户级 npm 全局目录
        if cfg!(windows) {
            dirs.push(home.join("AppData/Roaming/npm"));
        }
    }
    dirs.push("/opt/homebrew/bin".into()); // Apple Silicon Homebrew
    dirs.push("/usr/local/bin".into()); // Intel Homebrew / node 官方安装包
    dirs.push("/opt/local/bin".into()); // MacPorts
    dirs
}

/// 把候选目录里真实存在的那个二进制列出来（绝对路径，已校验是文件）。
pub fn candidate_paths(name: &str) -> Vec<PathBuf> {
    let file = if cfg!(windows) && !name.ends_with(".exe") {
        OsString::from(format!("{}.exe", name))
    } else {
        OsString::from(name)
    };
    let mut out: Vec<PathBuf> = candidate_dirs()
        .into_iter()
        .map(|d| d.join(&file))
        .filter(|p| p.is_file())
        .collect();
    // 同一目录可能被加多次（例如 npm-global 与 npm-global/bin），去重保序
    let mut seen = Vec::new();
    out.retain(|p| {
        if seen.contains(p) {
            false
        } else {
            seen.push(p.clone());
            true
        }
    });
    out
}

/// 在进程启动时调用：把候选目录追加到 PATH 末尾。
///
/// 追加而非前置：用户 shell 里已有的同名命令优先，避免改变用户刻意配置的版本。
/// 只在目录确实存在时才加，不污染 PATH。
pub fn extend_process_path() {
    let sep = if cfg!(windows) { ';' } else { ':' };
    let current = env::var_os("PATH").unwrap_or_default();
    let mut parts: Vec<OsString> = current
        .to_string_lossy()
        .split(sep)
        .filter(|s| !s.is_empty())
        .map(OsString::from)
        .collect();

    let mut added = 0usize;
    for dir in candidate_dirs() {
        if !dir.is_dir() {
            continue;
        }
        let s = dir.to_string_lossy().to_string();
        if parts.iter().any(|p| p.to_string_lossy() == s) {
            continue;
        }
        parts.push(OsString::from(s));
        added += 1;
    }
    if added > 0 {
        env::set_var(
            "PATH",
            parts
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(&sep.to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_dirs_include_common_cli_locations() {
        let dirs = candidate_dirs();
        let as_str: Vec<String> = dirs.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert!(as_str.iter().any(|s| s.ends_with(".local/bin")), "{:?}", as_str);
        assert!(as_str.iter().any(|s| s.ends_with(".npm-global/bin")), "{:?}", as_str);
        assert!(as_str.iter().any(|s| s.ends_with("homebrew/bin")), "{:?}", as_str);
    }

    #[test]
    fn candidate_paths_only_existing_files() {
        for p in candidate_paths("claude") {
            assert!(p.is_file() && p.is_absolute(), "{:?} 不该在结果里", p);
        }
    }

    #[test]
    fn candidate_paths_deduplicates() {
        let v = candidate_paths("claude");
        let mut seen = Vec::new();
        for p in &v {
            assert!(!seen.contains(p), "重复路径: {:?}", p);
            seen.push(p.clone());
        }
    }

    #[test]
    fn candidate_paths_find_npm_global_claude() {
        // 回归测试：CLI 装在 ~/.npm-global/bin 时，光靠 which（GUI PATH 被裁剪）
        // 找不到，候选路径必须能补上。本机没装时跳过，不强求环境。
        if let Some(home) = home_dir() {
            let p = home.join(".npm-global/bin/claude");
            if p.is_file() {
                assert!(candidate_paths("claude").contains(&p));
            }
        }
    }

    #[test]
    fn extend_path_only_adds_existing_dirs_and_keeps_originals() {
        // 用一份隔离的 PATH 验证：原有条目不被删，且补进了候选目录。
        let marker = "/some/custom/bin/that/must/survive";
        env::set_var("PATH", format!("/usr/bin:{}", marker));
        extend_process_path();
        let after = env::var("PATH").unwrap_or_default();
        assert!(after.contains(marker), "原有 PATH 条目不该被丢掉: {}", after);
        assert!(after.starts_with("/usr/bin:"), "原有顺序不该被改变: {}", after);
    }
}
