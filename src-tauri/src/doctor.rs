//! 设置页「测试」按钮背后的体检逻辑。
//!
//! 结论统一是 ok / warn / fail 三档，前端只按这三档上色：
//! - `ok`   ：确认可用
//! - `warn` ：能连通，但有一件事没法离线确认（例如 Cookie 是否过期），需要人工留意
//! - `fail` ：明确不可用，必须处理
//!
//! 各凭证的校验强度不一样，这里如实区分、不夸大：
//! - **TAPD 令牌**：有公开 API，能精确判定「有效 / 过期 / 无权限」，还能取回昵称与项目数
//! - **蓝湖 / CoDesign Cookie**：平台没有公开的令牌校验接口，只能验「格式 + 平台连通 + MCP 通道握手」。
//!   过期与否要等真正读设计稿才会暴露，所以给 warn，并在提示里说明该看哪里
//! - **Figma**：远程 MCP 探活（401 = 待浏览器授权，属正常状态）、桌面端探端口
//! - **Claude CLI**：语言模型这一层，跑一次 `--version`

use serde::Serialize;
use std::time::Duration;

/// 一次体检的结论。字段少、语义固定，前端直接渲染。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    /// ok | warn | fail
    pub level: &'static str,
    /// 一句话结论（放得下就一句话说完）
    pub summary: String,
    /// 明细：确认了什么、没确认什么
    pub detail: String,
    /// 怎么处理
    pub hint: String,
}

impl CheckResult {
    fn base(level: &'static str, summary: impl Into<String>) -> Self {
        Self {
            level,
            summary: summary.into(),
            detail: String::new(),
            hint: String::new(),
        }
    }

    pub fn ok(summary: impl Into<String>) -> Self {
        Self::base("ok", summary)
    }
    pub fn warn(summary: impl Into<String>) -> Self {
        Self::base("warn", summary)
    }
    pub fn fail(summary: impl Into<String>) -> Self {
        Self::base("fail", summary)
    }
    pub fn detail(mut self, d: impl Into<String>) -> Self {
        self.detail = d.into();
        self
    }
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = h.into();
        self
    }
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n).collect();
        format!("{}…", t)
    }
}

fn http_client(secs: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(secs))
        // 不自动跟随跳转：跳去登录页本身就是「未登录」的信号
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {}", e))
}

/// 探测平台域名，返回 (状态码, 跳转目标)。
fn probe_host(url: &str, cookie: &str) -> Result<(u16, Option<String>), String> {
    let client = http_client(12)?;
    let mut req = client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36")
        .header("Accept", "text/html,application/json,*/*");
    if !cookie.trim().is_empty() {
        req = req.header("Cookie", cookie.trim());
    }
    let resp = req.send().map_err(|e| format!("连不上 {}：{}", url, e))?;
    let status = resp.status().as_u16();
    let loc = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    Ok((status, loc))
}

/// 把 HTTP 结果翻成结论。抽成纯函数，方便直接喂状态码测。
pub(crate) fn classify_http(status: u16, location: Option<&str>) -> (&'static str, String) {
    let loc = location.unwrap_or("").to_lowercase();
    let looks_login = ["login", "signin", "passport", "sso", "auth"]
        .iter()
        .any(|k| loc.contains(k));
    match status {
        200..=299 => ("ok", "平台可访问".to_string()),
        300..=399 if looks_login => (
            "fail",
            "被重定向到登录页，说明这条 Cookie 已失效".to_string(),
        ),
        300..=399 => ("ok", format!("平台可访问（跳转到 {}）", short(&loc, 60))),
        401 | 403 => ("fail", format!("平台返回 HTTP {}，凭证被拒绝", status)),
        404 => ("warn", "探测地址返回 404（接口变更），无法据此判断".to_string()),
        0 => ("warn", "没拿到响应".to_string()),
        _ => ("warn", format!("平台返回 HTTP {}，无法据此判断", status)),
    }
}

/// 本地静态检查：粘贴是否规范、有没有常见会话字段。
/// 返回 (硬错误, 提醒)。硬错误会直接判 fail，不再浪费一次网络请求。
pub(crate) fn cookie_issues(cookie: &str, keys: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut warns = Vec::new();
    let c = cookie.trim();
    if c.is_empty() {
        errors.push("没有填写 Cookie".to_string());
        return (errors, warns);
    }
    if !c.contains('=') {
        errors.push("不像 Cookie：至少要形如 name=value; name2=value2".to_string());
    }
    if c.to_lowercase().starts_with("cookie:") {
        warns.push("把请求头里的「Cookie:」前缀一起粘进来了，MCP 只需要后面的 name=value 部分".to_string());
    }
    if c.contains('\n') || c.contains('\r') {
        warns.push("Cookie 里有换行，部分 MCP 会把它当成多行而解析失败，建议压成一行".to_string());
    }
    if !keys.iter().any(|k| c.to_lowercase().contains(k)) {
        warns.push(format!(
            "没看到常见的会话字段（{}），确认复制的是整条 Cookie 而不是其中一段",
            keys.join(" / ")
        ));
    }
    (errors, warns)
}

const LANHU_KEYS: &[&str] = &["phpsessid", "session", "token", "uid", "lanhu"];
const CODESIGN_KEYS: &[&str] = &["uin", "skey", "uid", "sessionid", "session", "token"];

/// TAPD 令牌：唯一能精确判定过期的凭证。
pub fn check_tapd(token: &str) -> CheckResult {
    let t = crate::tapd::normalize_token(token);
    if t.trim().is_empty() {
        return CheckResult::fail("没有可测试的令牌")
            .detail("本机没保存 TAPD 令牌，输入框也是空的")
            .hint("TAPD → 我的设置 → 个人访问令牌，创建一个粘贴上来");
    }
    match crate::tapd::fetch_current_user(&t) {
        Ok(nick) => {
            // 再拉一次项目列表：能确认令牌不只是能取昵称，还真的有业务权限
            let projects = crate::tapd::fetch_projects(&t).map(|p| p.len()).unwrap_or(0);
            let mut r = CheckResult::ok(format!("令牌有效，当前身份 {}", nick))
                .detail(format!("TAPD API 已确认令牌可鉴权，可访问 {} 个项目", projects));
            if projects == 0 {
                r = CheckResult::warn(format!("令牌有效（{}），但没有可访问的项目", nick))
                    .detail("鉴权通过，返回的项目列表是空的".to_string())
                    .hint("确认这个账号被加进了某个 TAPD 项目");
            }
            r
        }
        Err(e) => {
            let lower = e.to_lowercase();
            // tapd.rs 的错误文案已经区分了「令牌失效」和「没权限」，这里按词兜住
            if lower.contains("access token") || lower.contains("令牌无效") || lower.contains("http 401") {
                CheckResult::fail("令牌已过期或无效")
                    .detail(e)
                    .hint("重新创建一个个人访问令牌再粘贴：TAPD → 我的设置 → 个人访问令牌")
            } else if lower.contains("permission") || lower.contains("权限") || lower.contains("http 403") {
                CheckResult::warn("令牌能通过鉴权，但拿不到数据")
                    .detail(e)
                    .hint("找项目管理员把这个账号加进项目")
            } else {
                CheckResult::fail("测试失败").detail(e).hint("检查网络后重试")
            }
        }
    }
}

/// 蓝湖 Cookie。
pub fn check_lanhu(cookie: &str) -> CheckResult {
    let cookie = cookie.trim();
    let (errors, warns) = cookie_issues(cookie, LANHU_KEYS);
    if !errors.is_empty() {
        return CheckResult::fail(errors.join("；"))
            .hint("登录 lanhuapp.com → F12 → Network → 复制任意请求的 Cookie 请求头");
    }

    let mut detail = Vec::new();
    if !warns.is_empty() {
        detail.push(warns.join("；"));
    }

    // 1) 平台连通
    let (net_level, net_msg) = match probe_host("https://lanhuapp.com/", cookie) {
        Ok((status, loc)) => classify_http(status, loc.as_deref()),
        Err(e) => ("warn", e),
    };
    detail.push(format!("蓝湖站点：{}", net_msg));
    if net_level == "fail" {
        return CheckResult::fail("Cookie 已失效（被跳转登录页）")
            .detail(detail.join("\n"))
            .hint("重新登录蓝湖，复制一条新的 Cookie");
    }

    // 2) MCP 通道握手：这是真正决定「分析能不能跑」的一步
    let args = vec!["-y".to_string(), "mcp-lanhu".to_string()];
    let envs = vec![("LANHU_COOKIE".to_string(), cookie.to_string())];
    match crate::mcp_probe::probe(crate::mcp_probe::npx_program(), &args, &envs, Duration::from_secs(60)) {
        Ok(p) => {
            detail.push(format!(
                "MCP 通道：{} v{} 握手成功，{} 个工具（{}）",
                p.server_name,
                p.server_version,
                p.tools.len(),
                short(&p.tools.join(" / "), 80)
            ));
            CheckResult::warn("格式与 MCP 通道都通，过期与否要等真正读稿")
                .detail(detail.join("\n"))
                .hint("Cookie 的校验发生在读取设计稿时：点「分析设计稿」跑一次，若报未登录就重新复制 Cookie")
        }
        Err(e) if e.contains("无法启动") => {
            detail.push(format!("MCP 通道：{}", e));
            CheckResult::warn("Cookie 看着没问题，但 MCP 起不来")
                .detail(detail.join("\n"))
                .hint("装 Node.js（含 npx）后重试；这也是分析设计稿的前置条件")
        }
        Err(e) => {
            detail.push(format!("MCP 通道：{}", e));
            CheckResult::fail("MCP 通道握手失败")
                .detail(detail.join("\n"))
                .hint("先确认网络能访问 npm registry；仍失败就重试一次（首次要下载依赖）")
        }
    }
}

/// CoDesign：填了 Cookie 走 Cookie 模式，留空走扫码登录，两种都算可用。
pub fn check_codesign(cookie: &str) -> CheckResult {
    let cookie = cookie.trim();
    if cookie.is_empty() {
        return CheckResult::ok("扫码登录模式（不需要 Cookie）")
            .detail("没配 Cookie 时用 codesign-mcp-v2，首次分析会拉起浏览器让你扫码")
            .hint("如果扫码一直失败，也可以登录 codesign.qq.com 复制 Cookie 填进来");
    }

    let (errors, warns) = cookie_issues(cookie, CODESIGN_KEYS);
    if !errors.is_empty() {
        return CheckResult::fail(errors.join("；"))
            .hint("登录 codesign.qq.com → F12 → Network → 复制任意请求的 Cookie 请求头");
    }

    let mut detail = Vec::new();
    if !warns.is_empty() {
        detail.push(warns.join("；"));
    }

    let (net_level, net_msg) = match probe_host("https://codesign.qq.com/", cookie) {
        Ok((status, loc)) => classify_http(status, loc.as_deref()),
        Err(e) => ("warn", e),
    };
    detail.push(format!("CoDesign 站点：{}", net_msg));
    if net_level == "fail" {
        return CheckResult::fail("Cookie 已失效（被跳转登录页）")
            .detail(detail.join("\n"))
            .hint("重新登录 CoDesign，复制一条新的 Cookie");
    }

    let args = vec!["-y".to_string(), "codesign-mcp-server".to_string()];
    let envs = vec![("CODESIGN_COOKIE".to_string(), cookie.to_string())];
    match crate::mcp_probe::probe(crate::mcp_probe::npx_program(), &args, &envs, Duration::from_secs(60)) {
        Ok(p) => {
            detail.push(format!(
                "MCP 通道：{} v{} 握手成功，{} 个工具（{}）",
                p.server_name,
                p.server_version,
                p.tools.len(),
                short(&p.tools.join(" / "), 80)
            ));
            CheckResult::warn("格式与 MCP 通道都通，过期与否要等真正读稿")
                .detail(detail.join("\n"))
                .hint("若分析设计稿时报未登录，重新复制 Cookie；也可以清空 Cookie 改用扫码登录")
        }
        Err(e) if e.contains("无法启动") => {
            detail.push(format!("MCP 通道：{}", e));
            CheckResult::warn("Cookie 看着没问题，但 MCP 起不来")
                .detail(detail.join("\n"))
                .hint("装 Node.js（含 npx）后重试")
        }
        Err(e) => {
            detail.push(format!("MCP 通道：{}", e));
            CheckResult::fail("MCP 通道握手失败")
                .detail(detail.join("\n"))
                .hint("先确认网络能访问 npm registry；仍失败就重试一次（首次要下载依赖）")
        }
    }
}

/// Figma：远程靠浏览器 OAuth（我们这边没有令牌可测），桌面端靠 3845 端口。
pub fn check_figma(mode: &str) -> CheckResult {
    let desktop = mode.eq_ignore_ascii_case("desktop");
    if desktop {
        return match probe_host("http://127.0.0.1:3845/mcp", "") {
            Ok((status, _)) if status != 0 && status < 500 => CheckResult::ok("Figma 桌面端已就绪")
                .detail(format!("127.0.0.1:3845 有响应（HTTP {}）", status))
                .hint("保持 Figma 桌面端开着，并在里面对目标文件启用 Dev Mode MCP"),
            Ok((status, _)) => CheckResult::fail("Figma 桌面端响应异常")
                .detail(format!("127.0.0.1:3845 返回 HTTP {}", status))
                .hint("在 Figma 桌面端里开启 Dev Mode MCP Server"),
            Err(_) => CheckResult::fail("没检测到 Figma 桌面端服务")
                .detail("127.0.0.1:3845 无响应：桌面端没开，或 Dev Mode MCP Server 没启用")
                .hint("打开 Figma 桌面端 → 首选项 → 启用 Dev Mode MCP Server"),
        };
    }

    // 远程：POST 一次 initialize。401 = 服务在、但还没授权（这是正常待授权状态）
    let client = match http_client(15) {
        Ok(c) => c,
        Err(e) => return CheckResult::fail("测试失败").detail(e),
    };
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "forge-doctor", "version": "0.1.0" }
        }
    });
    let resp = client
        .post("https://mcp.figma.com/mcp")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&body)
        .send();
    match resp {
        Ok(r) => {
            let status = r.status().as_u16();
            let unauthorized = r.headers().contains_key("www-authenticate");
            if status == 200 {
                CheckResult::ok("Figma 远程 MCP 可达且已授权")
                    .detail("initialize 正常返回，Claude 可以直接调用")
                    .hint("")
            } else if status == 401 || unauthorized {
                CheckResult::warn("Figma 远程 MCP 可达，等待浏览器授权")
                    .detail("端点要求 OAuth：首次在 Claude 里调用设计稿时，会弹浏览器让你点一次「允许」")
                    .hint("如果一直不弹窗，切到「桌面端」模式，用 Figma 本机的 Dev Mode MCP")
            } else {
                CheckResult::warn(format!("Figma 远程 MCP 返回 HTTP {}", status))
                    .detail(short(&r.text().unwrap_or_default(), 200))
                    .hint("稍后重试；或切到桌面端模式")
            }
        }
        Err(e) => CheckResult::fail("连不上 Figma 远程 MCP")
            .detail(format!("{}", e))
            .hint("检查网络/代理；或切到桌面端模式"),
    }
}

/// Claude CLI：没有它后面的分析、复刻、对话全都跑不了。
pub fn check_claude(bin: Option<&str>) -> CheckResult {
    let path = match crate::claude_runner::find_claude(bin) {
        Ok(p) => p,
        Err(e) => {
            return CheckResult::fail("Claude CLI 未安装或不在 PATH 里")
                .detail(e)
                .hint("点下面的「一键安装」，装完自动接管路径")
        }
    };

    let mut detail = vec![format!("可执行文件：{}", path)];
    let node = which::which("node")
        .ok()
        .or_else(|| crate::path_ext::candidate_paths("node").into_iter().next());
    if let Some(node) = node {
        detail.push(format!("Node.js：{}", node.to_string_lossy()));
    } else {
        detail.push("Node.js：未检测到（MCP 通道会用到）".to_string());
    }

    match std::process::Command::new(&path).arg("--version").output() {
        Ok(out) if out.status.success() => {
            let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let v = if v.is_empty() {
                String::from_utf8_lossy(&out.stderr).trim().to_string()
            } else {
                v
            };
            detail.insert(0, format!("版本：{}", short(&v, 60)));
            CheckResult::ok(format!("Claude CLI 就绪（{}）", short(&v, 40)))
                .detail(detail.join("\n"))
                .hint("")
        }
        Ok(out) => CheckResult::warn("claude 命令存在，但执行失败")
            .detail(format!(
                "退出码 {}；{}",
                out.status.code().unwrap_or(-1),
                short(&String::from_utf8_lossy(&out.stderr), 200)
            ))
            .hint("试着重装一次：设置 → 一键安装"),
        Err(e) => CheckResult::warn("找到了 claude 但跑不起来")
            .detail(format!("{}", e))
            .hint("确认这个路径有可执行权限，或重装"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_cookie_is_a_hard_error() {
        let (e, w) = cookie_issues("   ", LANHU_KEYS);
        assert_eq!(e.len(), 1, "空 Cookie 只有一个错误");
        assert!(w.is_empty());
    }

    #[test]
    fn cookie_without_equals_is_rejected() {
        let (e, _) = cookie_issues("just-a-random-string", LANHU_KEYS);
        assert!(e[0].contains("name=value"), "{:?}", e);
    }

    #[test]
    fn header_prefix_and_newline_are_warned_not_fatal() {
        // 这两种粘贴事故很常见，但纠正后能用，不该直接判失败
        let (e, w) = cookie_issues("Cookie: PHPSESSID=abc;\nsession=x", LANHU_KEYS);
        assert!(e.is_empty(), "不该判硬错误: {:?}", e);
        assert_eq!(w.len(), 2, "前缀和换行各要提醒一次: {:?}", w);
    }

    #[test]
    fn missing_session_fields_is_warned() {
        // 只粘了半段 Cookie：能解析但不是整条，给提醒
        let (e, w) = cookie_issues("foo=bar", LANHU_KEYS);
        assert!(e.is_empty());
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("PHPSESSID") || w[0].contains("phpsessid"), "{}", w[0]);
    }

    #[test]
    fn known_session_field_passes_without_warning() {
        let (e, w) = cookie_issues("PHPSESSID=abc123; token=zzz", LANHU_KEYS);
        assert!(e.is_empty() && w.is_empty(), "{:?} {:?}", e, w);
    }

    #[test]
    fn redirect_to_login_means_expired() {
        let (lv, msg) = classify_http(302, Some("https://lanhuapp.com/user/login?redirect=x"));
        assert_eq!(lv, "fail");
        assert!(msg.contains("已失效"), "{}", msg);
    }

    #[test]
    fn redirect_elsewhere_is_fine() {
        let (lv, _) = classify_http(302, Some("https://lanhuapp.com/web/#/item"));
        assert_eq!(lv, "ok");
    }

    #[test]
    fn http_401_and_403_are_expired() {
        assert_eq!(classify_http(401, None).0, "fail");
        assert_eq!(classify_http(403, None).0, "fail");
    }

    #[test]
    fn http_200_is_ok_and_404_is_unknown() {
        assert_eq!(classify_http(200, None).0, "ok");
        assert_eq!(classify_http(404, None).0, "warn", "404 说明不了凭证好坏");
        assert_eq!(classify_http(503, None).0, "warn");
    }

    #[test]
    fn empty_tapd_token_fails_fast_without_network() {
        // 没有令牌时必须立刻给结论，不能去发请求
        let r = check_tapd("   ");
        assert_eq!(r.level, "fail");
        assert!(r.hint.contains("个人访问令牌"), "{}", r.hint);
    }

    #[test]
    fn codesign_without_cookie_is_scan_mode_ok() {
        // 空 Cookie 不是错误：CoDesign 支持扫码登录
        let r = check_codesign("");
        assert_eq!(r.level, "ok");
        assert!(r.summary.contains("扫码"), "{}", r.summary);
    }

    #[test]
    fn result_serializes_to_camel_case() {
        let r = CheckResult::ok("ok").detail("d").hint("h");
        let j = serde_json::to_string(&r).unwrap();
        assert!(j.contains("\"level\":\"ok\""), "{}", j);
        assert!(j.contains("\"summary\":\"ok\""));
        assert!(j.contains("\"detail\":\"d\""));
    }
}
