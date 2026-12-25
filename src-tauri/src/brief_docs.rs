//! 新建项目「原型骨架」文档上传：读取本机 md / txt / Word 等文档文本，
//! 并把上传内容归档到项目 `.forge/brief-docs/`，供规划、原型、玩法设计卡、数值卡、
//! 需求 / 验收卡与后续对话 / 代码生成继续引用和提炼。
//!
//! 全程只读本机文件，不联网；只复制提取后的文字到项目自己的 `.forge/`（已在忽略规则里），
//! 不会改动或删除用户原文件。

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// 单个上传文档体积上限（8 MB）。
pub const MAX_DOC_BYTES: u64 = 8 * 1024 * 1024;
/// 单个文档提取文本上限（字符）。
pub const MAX_DOC_CHARS: usize = 30_000;
/// 一次最多载入的文档数量。
pub const MAX_DOCS: usize = 8;
/// 归档目录（相对项目根，随 `.forge/` 被忽略）。
pub const BRIEF_DOCS_REL: &str = ".forge/brief-docs";

/// 前端上传 / 创建项目时带的文档内容（已提取文本）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BriefDocInput {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub text: String,
}

/// 读取文档后的返回（前端展示与传入生成流程）。
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BriefDoc {
    pub name: String,
    pub path: String,
    pub ext: String,
    pub text: String,
    pub chars: usize,
    pub truncated: bool,
}

/// 读取本机文档并提取文本。支持：
/// - `.md` / `.markdown` / `.mdx` / `.txt` / `.text` / `.csv` / `.json` / `.yaml` / `.yml` / `.log`
/// - `.html` / `.htm` / `.xml`（去标签）
/// - `.docx`（zip 内 `word/document.xml` 段落文本）
/// - `.odt`（zip 内 `content.xml` 文本）
/// - `.doc`（旧版 Word 二进制文本保守抽取）
/// - `.rtf`（RTF 控制字剥离）
pub fn read_document(path: &str) -> Result<BriefDoc, String> {
    let raw_path = path.trim();
    if raw_path.is_empty() {
        return Err("请选择要上传的文档（支持 md / txt / Word 等）".to_string());
    }
    let p = Path::new(raw_path);
    if !p.is_file() {
        return Err(format!(
            "找不到文档：{}；请确认文件还在原位置、有读取权限后重试。",
            p.display()
        ));
    }
    let bytes_len = fs::metadata(p)
        .map_err(|e| format!("读取文档信息失败（{}）：{}", p.display(), e))?
        .len();
    if bytes_len > MAX_DOC_BYTES {
        return Err(format!(
            "文档太大（{:.1} MB）：{}。请精简到 {} MB 以内，或拆成多份再上传。",
            bytes_len as f64 / 1_048_576.0,
            p.display(),
            MAX_DOC_BYTES / 1_048_576
        ));
    }
    let name = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("document")
        .to_string();
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = fs::read(p).map_err(|e| {
        format!(
            "读取文档失败（{}）：{}。请确认文件没有被其它程序占用，或另存一份后重试。",
            name, e
        )
    })?;
    let raw = extract_text(&ext, &bytes, &name)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "文档「{}」里没有提取到可用文字：请确认不是纯图片 / 扫描件，或另存为 .docx / .md / .txt 后重试。",
            name
        ));
    }
    let (text, truncated) = truncate_chars(trimmed, MAX_DOC_CHARS);
    let chars = text.chars().count();
    Ok(BriefDoc {
        name,
        path: p.to_string_lossy().to_string(),
        ext,
        text,
        chars,
        truncated,
    })
}

fn extract_text(ext: &str, bytes: &[u8], name: &str) -> Result<String, String> {
    match ext {
        "md" | "markdown" | "mdx" | "txt" | "text" | "csv" | "json" | "yaml" | "yml" | "log" => {
            Ok(clean_extracted(&decode_plain(bytes)))
        }
        "html" | "htm" | "xml" => Ok(clean_extracted(&xml_to_text(&decode_plain(bytes)))),
        "docx" => match zip_entry_text(bytes, "word/document.xml", "Word (.docx)") {
            Ok(t) => Ok(t),
            Err(e) => Err(format!("{}（文件：{}）", e, name)),
        },
        "odt" => match zip_entry_text(bytes, "content.xml", "OpenDocument (.odt)") {
            Ok(t) => Ok(t),
            Err(e) => Err(format!("{}（文件：{}）", e, name)),
        },
        "doc" => {
            let text = legacy_doc_text(bytes);
            if text.trim().chars().count() < 20 {
                Err(format!(
                    "旧版 .doc 文档「{}」无法可靠提取文字：请在 Word 里「另存为 .docx / .txt / .md」后再上传。",
                    name
                ))
            } else {
                Ok(text)
            }
        }
        "rtf" => {
            let text = rtf_text(&decode_plain(bytes));
            if text.trim().is_empty() {
                Err(format!(
                    "RTF 文档「{}」没有提取到可用文字：请另存为 .docx / .md / .txt 后再上传。",
                    name
                ))
            } else {
                Ok(text)
            }
        }
        _ => Err(format!(
            "暂不支持「.{}」文档（{}）：请上传 md / txt / Word（docx / doc）/ rtf / odt 文档。",
            if ext.is_empty() { "未知格式" } else { ext },
            name
        )),
    }
}

fn decode_plain(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).to_string();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], true);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], false);
    }
    // 无 BOM 的 UTF-16LE：偶数位大量 0x00
    let sample = &bytes[..bytes.len().min(2048)];
    let pairs = sample.len() / 2;
    if pairs >= 16 {
        let zeros = sample.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
        if zeros * 3 > pairs {
            return decode_utf16(bytes, true);
        }
    }
    String::from_utf8_lossy(bytes).to_string()
}

fn decode_utf16(bytes: &[u8], little: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| {
            if little {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

/// 轻量 XML / HTML 去标签：保留段落换行与实体。
fn xml_to_text(xml: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = xml.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '<' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '>' {
                j += 1;
            }
            let tag: String = chars[i..=j.min(chars.len() - 1)].iter().collect();
            let tag_l = tag.to_ascii_lowercase();
            let is_break = tag_l.starts_with("</w:p")
                || tag_l.starts_with("</a:p")
                || tag_l.starts_with("</text:p")
                || tag_l.starts_with("</w:tr")
                || tag_l.starts_with("</table:table-row")
                || tag_l.contains("w:br")
                || tag_l.contains("w:cr")
                || tag_l == "<br>"
                || tag_l == "<br/>"
                || tag_l == "<br />"
                || tag_l.starts_with("</div")
                || tag_l.starts_with("</p>")
                || tag_l.starts_with("</li>")
                || tag_l.starts_with("</h1")
                || tag_l.starts_with("</h2")
                || tag_l.starts_with("</h3");
            let is_tab = tag_l.contains("w:tab") || tag_l == "<tab/>" || tag_l == "<text:tab/>";
            if is_break {
                out.push('\n');
            } else if is_tab {
                out.push('\t');
            }
            i = j + 1;
            continue;
        }
        if c == '&' {
            let mut j = i + 1;
            while j < chars.len() && j < i + 12 && chars[j] != ';' && chars[j] != '&' && chars[j] != '<' {
                j += 1;
            }
            if j < chars.len() && chars[j] == ';' {
                let ent: String = chars[i + 1..j].iter().collect();
                let decoded = decode_entity(&ent);
                if let Some(ch) = decoded {
                    out.push(ch);
                    i = j + 1;
                    continue;
                }
            }
            out.push('&');
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn decode_entity(ent: &str) -> Option<char> {
    match ent {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = ent.strip_prefix('#') {
                dec.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                None
            }
        }
    }
}

fn clean_extracted(raw: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace('\r', "\n").split('\n') {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = collapsed.trim().to_string();
        if line.is_empty() {
            if !lines.last().map(|s| s.is_empty()).unwrap_or(true) {
                lines.push(String::new());
            }
        } else {
            lines.push(line);
        }
    }
    while lines.last().map(|s| s.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\n")
}

fn zip_entry_text(bytes: &[u8], entry: &str, label: &str) -> Result<String, String> {
    let cursor = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(cursor).map_err(|_| {
        format!(
            "不是有效的 {} 文档（无法作为 zip 解析）：请在原软件里另存为 .docx / .md / .txt 后重试。",
            label
        )
    })?;
    let mut file = zip.by_name(entry).map_err(|_| {
        format!(
            "{} 文档里没有找到正文（缺 {}）：请确认文件未损坏，或另存为 .md / .txt 后重试。",
            label, entry
        )
    })?;
    let mut raw = Vec::new();
    file.by_ref()
        .take(4_000_000)
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取 {} 文档正文失败：{}。请另存一份后重试。", label, e))?;
    let text = decode_plain(&raw);
    Ok(clean_extracted(&xml_to_text(&text)))
}

fn is_readable_char(c: char) -> bool {
    c == '\n'
        || c == '\r'
        || c == '\t'
        || (' '..='~').contains(&c)
        || ('\u{4E00}'..='\u{9FFF}').contains(&c)
        || ('\u{3000}'..='\u{303F}').contains(&c)
        || ('\u{FF00}'..='\u{FFEF}').contains(&c)
        || ('\u{2000}'..='\u{206F}').contains(&c)
}

/// 旧版 .doc：OLE 二进制里正文常是 UTF-16LE（或 8 位文本）；保守抽取连续可读片段。
fn legacy_doc_text(bytes: &[u8]) -> String {
    let mut utf16 = String::new();
    let mut cur = String::new();
    let mut run_len = 0usize;
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let u = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let ok = char::from_u32(u as u32)
            .filter(|c| is_readable_char(*c))
            .is_some();
        if ok {
            let ch = char::from_u32(u as u32).unwrap_or(' ');
            cur.push(if ch == '\r' { '\n' } else { ch });
            run_len += 1;
            i += 2;
            continue;
        }
        if run_len >= 4 {
            utf16.push_str(&cur);
            utf16.push('\n');
        }
        cur.clear();
        run_len = 0;
        i += 2;
    }
    if run_len >= 4 {
        utf16.push_str(&cur);
    }
    let utf16 = clean_extracted(&utf16);

    let lossy = clean_extracted(&String::from_utf8_lossy(bytes));
    let lossy_clean: String = lossy
        .chars()
        .filter(|c| is_readable_char(*c) || *c == '\n' || *c == ' ')
        .collect();
    let lossy_clean = clean_extracted(&lossy_clean);
    if utf16.chars().count() >= lossy_clean.chars().count() {
        utf16
    } else {
        lossy_clean
    }
}

fn flush_hex(buf: &mut Vec<u8>, out: &mut String) {
    if !buf.is_empty() {
        out.push_str(&String::from_utf8_lossy(buf));
        buf.clear();
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 轻量 RTF 文本抽取：剥离控制字 / 字体表 / 图片组，处理 \uN 与 \'hh。
fn rtf_text(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::new();
    let mut stack: Vec<bool> = Vec::new();
    let mut skip = false;
    let mut hex_buf: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'{' {
            stack.push(skip);
            i += 1;
            continue;
        }
        if b == b'}' {
            skip = stack.pop().unwrap_or(false);
            flush_hex(&mut hex_buf, &mut out);
            i += 1;
            continue;
        }
        if b == b'\\' {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            let c = bytes[i] as char;
            if c == '*' {
                skip = true;
                i += 1;
                continue;
            }
            if c == '\'' {
                if i + 2 < bytes.len() {
                    let hi = hex_val(bytes[i + 1]);
                    let lo = hex_val(bytes[i + 2]);
                    if let (Some(h), Some(l)) = (hi, lo) {
                        hex_buf.push((h << 4) | l);
                    }
                    i += 3;
                    continue;
                }
                i += 1;
                continue;
            }
            if c == 'u' {
                i += 1;
                let start = i;
                if i < bytes.len() && bytes[i] == b'-' {
                    i += 1;
                }
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let num: i32 = src.get(start..i).and_then(|s| s.parse().ok()).unwrap_or(0);
                let u = if num < 0 { (num + 65536) as u32 } else { num as u32 };
                flush_hex(&mut hex_buf, &mut out);
                if !skip {
                    if let Some(ch) = char::from_u32(u) {
                        out.push(ch);
                    }
                }
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'?' {
                    i += 1;
                }
                continue;
            }
            if c.is_ascii_alphabetic() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word = src.get(start..i).unwrap_or("").to_ascii_lowercase();
                if i < bytes.len() && (bytes[i] == b'-' || bytes[i].is_ascii_digit()) {
                    if bytes[i] == b'-' {
                        i += 1;
                    }
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                if matches!(
                    word.as_str(),
                    "fonttbl"
                        | "colortbl"
                        | "stylesheet"
                        | "info"
                        | "pict"
                        | "object"
                        | "header"
                        | "footer"
                        | "listtable"
                        | "listoverridetable"
                        | "rsidtbl"
                        | "generator"
                        | "datastore"
                        | "themedata"
                ) {
                    skip = true;
                }
                if !skip {
                    if matches!(word.as_str(), "par" | "line" | "row" | "sect") {
                        flush_hex(&mut hex_buf, &mut out);
                        out.push('\n');
                    } else if word == "tab" {
                        flush_hex(&mut hex_buf, &mut out);
                        out.push('\t');
                    }
                }
                continue;
            }
            if c == '\\' || c == '{' || c == '}' {
                flush_hex(&mut hex_buf, &mut out);
                if !skip {
                    out.push(c);
                }
                i += 1;
                continue;
            }
            if c == '~' || c == '_' {
                flush_hex(&mut hex_buf, &mut out);
                if !skip {
                    out.push(' ');
                }
                i += 1;
                continue;
            }
            i += 1;
            continue;
        }
        if b >= 0x80 {
            flush_hex(&mut hex_buf, &mut out);
            if let Some(ch) = src.get(i..).and_then(|s| s.chars().next()) {
                if !skip {
                    out.push(ch);
                }
                i += ch.len_utf8();
                continue;
            }
        }
        flush_hex(&mut hex_buf, &mut out);
        if !skip {
            out.push(b as char);
        }
        i += 1;
    }
    clean_extracted(&out)
}

fn truncate_chars(s: &str, max: usize) -> (String, bool) {
    if s.chars().count() <= max {
        return (s.to_string(), false);
    }
    let mut out: String = s.chars().take(max).collect();
    out.push_str("\n…（文档过长，已截断，仅保留前部分）");
    (out, true)
}

fn clip(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    s.chars().take(max).collect::<String>() + "…"
}

fn safe_doc_filename(name: &str, ext: &str, index: usize) -> String {
    let raw = name.trim();
    let fallback = format!("doc-{}", index + 1);
    let stem_src = if raw.is_empty() { fallback.clone() } else { raw.to_string() };
    let mut stem = String::new();
    for ch in stem_src.chars() {
        if ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.' | ' ' | '(' | ')') {
            stem.push(ch);
        } else if !ch.is_whitespace() {
            stem.push('_');
        }
    }
    let stem = stem.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    let stem = if stem.is_empty() { fallback } else { stem };
    let base = Path::new(&stem)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(stem);
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    let e = match e.as_str() {
        "" => "md",
        "markdown" => "md",
        "text" => "txt",
        other => other,
    };
    format!("{}.{}", base, e)
}

fn is_text_like_ext(ext: &str) -> bool {
    matches!(
        ext,
        "md" | "markdown" | "mdx" | "txt" | "text" | "csv" | "json" | "yaml" | "yml" | "log" | "html" | "htm" | "xml"
    )
}

/// 把上传文档提取出的文字归档到 `.forge/brief-docs/`，返回归档文件名列表。
/// 只写项目内 `.forge/`，绝不移动或删除用户原文件。
pub fn archive(project_dir: &Path, docs: &[BriefDocInput]) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::new();
    let non_empty: Vec<&BriefDocInput> = docs
        .iter()
        .filter(|d| !d.text.trim().is_empty())
        .take(MAX_DOCS)
        .collect();
    if non_empty.is_empty() {
        return Ok(names);
    }
    let dir = project_dir.join(BRIEF_DOCS_REL);
    fs::create_dir_all(&dir).map_err(|e| format!("创建上传文档目录失败：{}", e))?;
    for (i, doc) in non_empty.iter().enumerate() {
        let orig_ext = doc
            .ext
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let store_ext = if is_text_like_ext(&orig_ext) {
            orig_ext.clone()
        } else {
            "txt".to_string()
        };
        let mut name = safe_doc_filename(&doc.name, &store_ext, i);
        let mut n = 2usize;
        while names.iter().any(|u| u.eq_ignore_ascii_case(&name)) || dir.join(&name).exists() {
            let base = Path::new(&name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("doc")
                .to_string();
            let ext = Path::new(&name)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("md")
                .to_string();
            name = format!("{}-{}.{}", base, n, ext);
            n += 1;
        }
        let header = if store_ext == orig_ext || orig_ext.is_empty() {
            String::new()
        } else {
            format!("<!-- 提取自 {}（{}） -->\n\n", doc.name.trim(), orig_ext)
        };
        let body = format!("{}{}\n", header, doc.text.trim());
        fs::write(dir.join(&name), body)
            .map_err(|e| format!("保存上传文档「{}」失败：{}", name, e))?;
        names.push(name);
    }
    Ok(names)
}

/// 项目已归档的上传文档名（按文件名排序）。
pub fn archived_names(project_dir: &Path) -> Vec<String> {
    let dir = project_dir.join(BRIEF_DOCS_REL);
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    names
}

pub fn has_archived_docs(project_dir: &Path) -> bool {
    !archived_names(project_dir).is_empty()
}

/// 读取已归档文档的合并文本（带文件名标题，按字符数截断）。
pub fn combined_text(project_dir: &Path, max_chars: usize) -> String {
    let dir = project_dir.join(BRIEF_DOCS_REL);
    let Ok(rd) = fs::read_dir(&dir) else {
        return String::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|n| !n.starts_with('.'))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    let mut out = String::new();
    for p in files {
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("document")
            .to_string();
        let text = fs::read_to_string(&p).unwrap_or_default();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let used = out.chars().count();
        if used >= max_chars {
            break;
        }
        let remaining = max_chars - used;
        if remaining < 120 {
            out.push_str("\n…（其余文档已省略，请直接 Read .forge/brief-docs/ 查看）");
            break;
        }
        out.push_str(&format!("\n【文档：{}】\n", name));
        let total = text.chars().count();
        let snippet: String = text.chars().take(remaining).collect();
        out.push_str(&snippet);
        if snippet.chars().count() < total {
            out.push_str("…（已截断，完整原文请 Read .forge/brief-docs/ 下对应文件）");
        }
        out.push('\n');
    }
    out.trim().to_string()
}

/// 前端直接传文档内容（还没落盘）时的合并文本，用于规划提示词。
pub fn combined_brief(docs: &[BriefDocInput]) -> String {
    let mut out = String::new();
    for d in docs.iter().filter(|d| !d.text.trim().is_empty()).take(MAX_DOCS) {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&d.text.trim());
        if out.chars().count() >= 4000 {
            break;
        }
    }
    clip(&out, 4000)
}

/// 没填 description / brief 时，从第一份文档里取一句摘要当项目描述。
pub fn first_summary(docs: &[BriefDocInput]) -> String {
    for d in docs {
        for line in d.text.lines() {
            let t = line.trim().trim_start_matches('#').trim();
            if t.chars().count() >= 4 {
                return clip(t, 120);
            }
        }
    }
    String::new()
}

/// 归档目录之外的文档名是否项目里存在（用于提示词）。
pub fn prompt_block(project_dir: &Path) -> String {
    let names = archived_names(project_dir);
    if names.is_empty() {
        return String::new();
    }
    let meta = crate::generator::read_meta(project_dir).unwrap_or_default();
    let is_game = crate::generator::normalize_kind(&meta.kind) == crate::generator::KIND_MINIGAME;
    let extract = if is_game {
        "提炼硬性要求：文档里写了具体玩法设定 / 数值时，必须把玩法规则、核心循环、操作、关卡、角色动作、技能与特效、胜负与重开、数值（生命 / 速度 / 伤害 / 冷却 / 经济 / 掉落 / 升级成本 / 难度曲线）提炼进玩法设计卡（.forge/game-design.md）、数值卡（.forge/game-balance.json）以及原型与代码；不能只当一句话描述、不能原样复述或遗漏数值；文档未写的才按通用玩法补齐并标注「（文档未写，按通用补齐）」。"
    } else {
        "提炼硬性要求：文档里写了具体需求时，必须把功能模块、页面、字段、流程、业务规则与验收项逐项提炼进需求 / 验收卡（.forge/product-spec.md）以及原型与代码，不能只当一句话描述、不能原样复述或遗漏文档里的功能点；文档未写的才按通用方案补齐。"
    };
    let excerpt = combined_text(project_dir, 4000);
    format!(
        "\n\n---\n【上传的原型骨架 / 需求文档（.forge/brief-docs/，必须先提炼，不要原样复述）】\n已上传文档：{}。\n{}\n（完整原文请 Read .forge/brief-docs/ 下对应文件。）\n文档摘录：\n{}\n",
        names.join("、"),
        extract,
        excerpt
    )
}

/// 创建项目前「规划架构」用的文档提炼提示词块（前端直接传文档内容时）。
pub fn plan_prompt_block(kind: &str, docs: &[BriefDocInput]) -> String {
    let list: Vec<&BriefDocInput> = docs
        .iter()
        .filter(|d| !d.text.trim().is_empty())
        .take(MAX_DOCS)
        .collect();
    if list.is_empty() {
        return String::new();
    }
    let is_game = crate::generator::normalize_kind(kind) == crate::generator::KIND_MINIGAME;
    let names: Vec<String> = list
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let n = d.name.trim();
            if n.is_empty() {
                format!("文档{}", i + 1)
            } else {
                n.to_string()
            }
        })
        .collect();
    let rules = if is_game {
        "2) 小游戏：文档里可能写了具体玩法设定、规则、关卡、角色 / 技能与数值（生命 / 伤害 / 移动速度 / 冷却 / 经济 / 掉落 / 升级成本 / 难度曲线）。必须先提炼成详细可执行的玩法原型：页面至少覆盖 开始 → 核心玩法（操作 + 分数 / 血量 / 计时等数值反馈）→ 胜负结算 → 重开；blocks 要具体到文档里的玩法元素与数值（如「血量 100」「攻击 12」「金币 100 起」「第 3 波出现远程怪」），interactions / notes 写清操作、命中、扣血、计分、掉落、升级等状态变化；文档里的玩法点不得遗漏，不要只写通用的开始 / 游戏 / 结算。"
    } else {
        "2) 非小游戏：把文档里的功能模块 / 页面 / 字段 / 流程逐项落进页面与 blocks，写清关键交互、参数与状态（加载中 / 空 / 错误 / 成功），不遗漏文档里提到的功能点。"
    };
    let mut out = format!(
        "\n\n【上传的原型骨架文档｜必须先提炼再规划，不要原样复述】\n用户上传了 {} 份文档：{}。文档里可能包含具体玩法设定、数值、规则、关卡、角色技能或业务需求。\n规划要求：\n1) 先从文档提炼出可执行结构：核心目标、主流程与分支、关键页面 / 界面、每页主要区块、操作与交互、状态与数值展示、异常 / 结算 / 重开等；\n{}\n3) summary 用一句精炼概括（不要照抄原文）。\n文档原文：\n",
        list.len(),
        names.join("、"),
        rules
    );
    let mut budget = 14_000usize;
    for (i, d) in list.iter().enumerate() {
        let text = d.text.trim();
        out.push_str(&format!("\n【文档{}：{}】\n", i + 1, names[i]));
        let take = budget.min(text.chars().count());
        let snippet: String = text.chars().take(take).collect();
        out.push_str(&snippet);
        budget = budget.saturating_sub(take);
        if snippet.chars().count() < text.chars().count() {
            out.push_str("…（已截断）");
        }
        out.push('\n');
        if budget == 0 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("forge-brief-docs-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_docx(path: &Path, xml: &str) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("word/document.xml", opts).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn reads_markdown_and_txt_with_utf8_and_utf16() {
        let root = tmp();
        let md = root.join("设计.md");
        fs::write(&md, "# 跑酷玩法\n\n- 吃金币 +10\n- 撞障碍 -1 血\n").unwrap();
        let doc = read_document(&md.to_string_lossy()).unwrap();
        assert_eq!(doc.name, "设计.md");
        assert_eq!(doc.ext, "md");
        assert!(doc.text.contains("吃金币 +10"), "{}", doc.text);
        assert!(!doc.truncated);
        assert_eq!(doc.chars, doc.text.chars().count());

        let txt = root.join("utf16.txt");
        let mut bytes = vec![0xFF, 0xFE];
        for u in "竖屏消除：三消得分".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        fs::write(&txt, bytes).unwrap();
        let doc2 = read_document(&txt.to_string_lossy()).unwrap();
        assert!(doc2.text.contains("竖屏消除：三消得分"), "{}", doc2.text);

        let missing = read_document(&root.join("没有.md").to_string_lossy()).unwrap_err();
        assert!(missing.contains("找不到文档"), "{}", missing);

        let bad = root.join("pic.png");
        fs::write(&bad, b"not a doc").unwrap();
        let err = read_document(&bad.to_string_lossy()).unwrap_err();
        assert!(err.contains("暂不支持") && err.contains("md / txt"), "{}", err);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_docx_and_rtf_and_truncates_long_text() {
        let root = tmp();
        let docx = root.join("玩法设计.docx");
        make_docx(
            &docx,
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document><w:body><w:p><w:r><w:t>核心玩法：横版打斗</w:t></w:r></w:p><w:p><w:r><w:t>血量 100，攻击 12 &amp; 暴击 1.5 倍</w:t></w:r></w:p></w:body></w:document>"#,
        );
        let doc = read_document(&docx.to_string_lossy()).unwrap();
        assert!(doc.text.contains("核心玩法：横版打斗"), "{}", doc.text);
        assert!(doc.text.contains("血量 100，攻击 12 & 暴击 1.5 倍"), "{}", doc.text);
        assert!(doc.text.contains('\n'), "段落应换行: {}", doc.text);

        let rtf = root.join("说明.rtf");
        fs::write(&rtf, r"{\rtf1\ansi{\fonttbl\f0 Arial;}\f0 \u26680?\u24515?\u29609?\u27861? \par \'e8\'e1\'e5\'e0}").unwrap();
        let doc = read_document(&rtf.to_string_lossy()).unwrap();
        assert!(doc.text.contains("核心玩法"), "{}", doc.text);

        let long = root.join("long.txt");
        fs::write(&long, "字".repeat(MAX_DOC_CHARS + 50)).unwrap();
        let doc = read_document(&long.to_string_lossy()).unwrap();
        assert!(doc.truncated);
        assert!(doc.text.contains("已截断"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn archives_docs_combines_text_and_builds_prompts() {
        let root = tmp();
        let proj = root.join("proj");
        fs::create_dir_all(proj.join(".forge")).unwrap();
        fs::write(
            proj.join(".forge/project.json"),
            r#"{"name":"跨端打斗","kind":"minigame","frontend":"phaser","orientation":"landscape"}"#,
        )
        .unwrap();
        let docs = vec![
            BriefDocInput {
                name: "玩法设计.md".into(),
                ext: "md".into(),
                text: "# 打斗玩法\n主角血量 100，攻击 12，第 3 波出现远程怪。".into(),
            },
            BriefDocInput {
                name: "设计文档.docx".into(),
                ext: "docx".into(),
                text: "技能：烈焰斩，冷却 6 秒，伤害 35。".into(),
            },
        ];
        let names = archive(&proj, &docs).unwrap();
        assert_eq!(names, vec!["玩法设计.md", "设计文档.txt"]);
        assert!(proj.join(".forge/brief-docs/玩法设计.md").is_file());
        let combined = combined_text(&proj, 2000);
        assert!(combined.contains("主角血量 100") && combined.contains("烈焰斩"), "{}", combined);
        assert!(has_archived_docs(&proj));
        assert_eq!(archived_names(&proj).len(), 2);

        let block = prompt_block(&proj);
        assert!(block.contains("必须先提炼") && block.contains("玩法设计.md") && block.contains("设计文档.txt"), "{}", block);
        assert!(block.contains("数值卡") && block.contains("不能只当一句话描述"), "{}", block);

        let plan = plan_prompt_block("minigame", &docs);
        assert!(plan.contains("具体玩法设定") && plan.contains("主角血量 100") && plan.contains("烈焰斩"), "{}", plan);
        let plan_pc = plan_prompt_block("pc", &docs);
        assert!(plan_pc.contains("功能模块") && plan_pc.contains("不遗漏"), "{}", plan_pc);
        assert_eq!(first_summary(&docs), "打斗玩法");
        fs::remove_dir_all(root).unwrap();
    }
}
