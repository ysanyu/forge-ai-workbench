//! 本地产物一致性清单与质检（v2.33.69）。
//!
//! 为 Blender 渲染、Sculta 工坊、短视频导出三类本地产物生成统一清单：
//! 文件名 / 大小 / 分辨率 / 时长 / SHA-256，并做一致性自检（缺失 / 损坏 / 规格不一致）。
//! 全部本机计算：不联网、不上传、不依赖任何 Key、不删除用户文件。
//! 清单写入用户选择的目录内 `manifest.json`（应用产物），再次生成时只覆盖
//! Forge 自己生成的清单，遇到用户手写清单会明确拒绝。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MANIFEST_NAME: &str = "manifest.json";
const GENERATOR: &str = "forge-artifact-manifest/1";
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
const SCAN_LIMIT: usize = 2000;

fn now_iso() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 清单里的一条产物记录。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactEntry {
    /// 相对被清单目录的路径（统一用 / 分隔）。
    pub path: String,
    pub name: String,
    /// blender | sculta | video | other，按目录名 / 扩展名推断。
    pub kind: String,
    pub bytes: u64,
    pub sha256: String,
    /// 图片 / 视频的像素尺寸（从文件头本地解析，读不到为空）。
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// 视频 / 音频时长秒（从容器头本地解析，读不到为空）。
    pub duration_seconds: Option<f64>,
    pub note: String,
}

/// 统一清单。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactManifest {
    pub generator: String,
    pub version: u32,
    pub generated_at: String,
    pub label: String,
    pub root: String,
    pub files: Vec<ArtifactEntry>,
    pub local_only: bool,
    pub note: String,
}

/// 质检报告：一处结论 + 逐条问题，前端表格直接渲染。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub ok: bool,
    pub checked: usize,
    pub missing: usize,
    pub corrupted: usize,
    pub mismatch: usize,
    pub headline: String,
    pub issues: Vec<VerifyIssue>,
    pub files: Vec<VerifyEntry>,
    pub manifest_path: String,
    pub generated_at: String,
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VerifyIssue {
    pub level: String,
    pub kind: String,
    pub path: String,
    pub detail: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VerifyEntry {
    pub path: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub expected_bytes: u64,
    pub actual_bytes: u64,
    pub expected_sha256: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_seconds: Option<f64>,
    pub detail: String,
}

/// 供 UI 传入的生成选项。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ManifestOptions {
    pub label: String,
    pub recursive: bool,
}

impl ArtifactManifest {
    pub fn is_forge_generated(&self) -> bool {
        self.generator == GENERATOR
    }
}

// ---------- SHA-256（纯 Rust，不新增依赖） ----------

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

/// 对内存中的字节计算 SHA-256（清单索引的校验和复用同一实现）。
pub fn sha256_text(data: &[u8]) -> String {
    let mut stream = Sha256Stream::new();
    stream.update(data);
    stream.finish()
}

fn sha256(data: &[u8]) -> String {
    sha256_text(data)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("打不开文件「{}」：{}", path.display(), e))?;
    let mut buf = [0u8; 64 * 1024];
    // 复用 sha256 的分块逻辑：流式喂数据，避免大视频整文件读入内存。
    let mut state = Sha256Stream::new();
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("读取文件「{}」失败：{}", path.display(), e))?;
        if n == 0 {
            break;
        }
        state.update(&buf[..n]);
    }
    Ok(state.finish())
}

/// 流式 SHA-256（供大文件使用），与 `sha256()` 同一算法。
struct Sha256Stream {
    h: [u32; 8],
    buffer: Vec<u8>,
    total: u64,
}

impl Sha256Stream {
    fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buffer: Vec::with_capacity(64),
            total: 0,
        }
    }

    fn update(&mut self, data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buffer.is_empty() {
            let full = &data[..data.len() - data.len() % 64];
            for block in full.chunks_exact(64) {
                compress(&mut self.h, block);
            }
            self.buffer.extend_from_slice(&data[full.len()..]);
        } else {
            self.buffer.extend_from_slice(data);
            while self.buffer.len() >= 64 {
                let block: Vec<u8> = self.buffer.drain(..64).collect();
                compress(&mut self.h, &block);
            }
        }
    }

    fn finish(mut self) -> String {
        let bit_len = self.total.wrapping_mul(8);
        self.buffer.push(0x80);
        while self.buffer.len() % 64 != 56 {
            self.buffer.push(0);
        }
        self.buffer.extend_from_slice(&bit_len.to_be_bytes());
        for block in self.buffer.chunks_exact(64) {
            compress(&mut self.h, block);
        }
        let mut out = String::with_capacity(64);
        for v in self.h {
            out.push_str(&format!("{:08x}", v));
        }
        out
    }
}

fn compress(h: &mut [u32; 8], block: &[u8]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

// ---------- 本地规格解析 ----------

fn read_head(path: &Path, len: usize) -> Vec<u8> {
    use std::io::Read;
    let mut buf = vec![0u8; len];
    if let Ok(mut f) = std::fs::File::open(path) {
        if let Ok(n) = f.read(&mut buf) {
            buf.truncate(n);
        }
    }
    buf
}

fn png_size(head: &[u8]) -> Option<(u32, u32)> {
    if head.len() >= 24 && &head[..8] == b"\x89PNG\r\n\x1a\n" {
        Some((
            u32::from_be_bytes([head[16], head[17], head[18], head[19]]),
            u32::from_be_bytes([head[20], head[21], head[22], head[23]]),
        ))
    } else {
        None
    }
}

fn jpeg_size(head: &[u8]) -> Option<(u32, u32)> {
    if head.len() < 4 || head[0] != 0xff || head[1] != 0xd8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < head.len() {
        if head[i] != 0xff {
            i += 1;
            continue;
        }
        let marker = head[i + 1];
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        let seg_len = u16::from_be_bytes([head[i + 2], head[i + 3]]) as usize;
        if seg_len < 2 || i + 2 + seg_len > head.len() {
            break;
        }
        if matches!(marker, 0xc0..=0xcf)
            && !matches!(marker, 0xc4 | 0xc8 | 0xcc)
            && seg_len >= 7
        {
            let h = u16::from_be_bytes([head[i + 5], head[i + 6]]) as u32;
            let w = u16::from_be_bytes([head[i + 7], head[i + 8]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += 2 + seg_len;
    }
    None
}

fn webp_size(head: &[u8]) -> Option<(u32, u32)> {
    if head.len() < 30 || &head[..4] != b"RIFF" || &head[8..12] != b"WEBP" {
        return None;
    }
    match &head[12..16] {
        b"VP8X" => {
            let w = u32::from_le_bytes([head[24], head[25], head[26], 0]) + 1;
            let h = u32::from_le_bytes([head[27], head[28], head[29], 0]) + 1;
            Some((w, h))
        }
        b"VP8 " => {
            let w = u16::from_le_bytes([head[26], head[27]]) & 0x3fff;
            let h = u16::from_le_bytes([head[28], head[29]]) & 0x3fff;
            Some((w as u32, h as u32))
        }
        _ => None,
    }
}

/// MP4/MOV：逐层找 `mvhd` box，读 timescale + duration（不解析编码细节）。
fn mp4_duration(path: &Path, head: &[u8]) -> Option<f64> {
    if head.len() < 12 {
        return None;
    }
    let brand = &head[4..8];
    if brand != b"ftyp" {
        return None;
    }
    use std::io::{Read, Seek, SeekFrom};
    let file_len = std::fs::metadata(path).ok()?.len();
    let mut f = std::fs::File::open(path).ok()?;
    let mut pos = 0u64;
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut hdr = [0u8; 8];
        f.read_exact(&mut hdr).ok()?;
        let size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let typ = &hdr[4..8];
        let header = if size == 1 {
            let mut ext = [0u8; 8];
            f.read_exact(&mut ext).ok()?;
            16u64
        } else {
            8u64
        };
        let body = if size == 0 {
            file_len.saturating_sub(pos + header)
        } else {
            size.saturating_sub(header)
        };
        if typ == b"mvhd" && body >= 20 {
            let mut mvhd = [0u8; 32];
            f.read_exact(&mut mvhd).ok()?;
            let version = mvhd[0];
            let (ts, dur) = if version == 1 {
                if body < 32 {
                    return None;
                }
                let ts = u32::from_be_bytes([mvhd[20], mvhd[21], mvhd[22], mvhd[23]]);
                let dur = u64::from_be_bytes([
                    mvhd[24], mvhd[25], mvhd[26], mvhd[27], mvhd[28], mvhd[29], mvhd[30], mvhd[31],
                ]);
                (ts, dur as f64)
            } else {
                let ts = u32::from_be_bytes([mvhd[12], mvhd[13], mvhd[14], mvhd[15]]);
                let dur = u32::from_be_bytes([mvhd[16], mvhd[17], mvhd[18], mvhd[19]]);
                (ts, dur as f64)
            };
            if ts > 0 && dur > 0.0 {
                return Some(dur / ts as f64);
            }
            return None;
        }
        if typ == b"moov" || typ == b"trak" || typ == b"mdia" {
            // 进入子 box：跳过 header
            pos += header;
            continue;
        }
        if size < header {
            break;
        }
        pos += size;
    }
    None
}

/// WAV 时长：RIFF/WAVE 头里的字节率换算（纯本机读取）。
fn wav_duration(head: &[u8]) -> Option<f64> {
    if head.len() < 44 || &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return None;
    }
    let mut i = 12;
    while i + 8 <= head.len() {
        let id = &head[i..i + 4];
        let len = u32::from_le_bytes([head[i + 4], head[i + 5], head[i + 6], head[i + 7]]) as usize;
        if id == b"fmt " && i + 8 + 16 <= head.len() {
            let byte_rate = u32::from_le_bytes([
                head[i + 8 + 8],
                head[i + 8 + 9],
                head[i + 8 + 10],
                head[i + 8 + 11],
            ]);
            if byte_rate == 0 {
                return None;
            }
            // data chunk 在 WAVE 中位于 fmt 之后；从头部扫描 data 长度。
            let mut j = i + 8 + len;
            while j + 8 <= head.len() {
                if &head[j..j + 4] == b"data" {
                    let data_len = u32::from_le_bytes([
                        head[j + 4], head[j + 5], head[j + 6], head[j + 7],
                    ]) as f64;
                    if data_len > 0.0 {
                        return Some(data_len / byte_rate as f64);
                    }
                }
                let step = u32::from_le_bytes([head[j + 4], head[j + 5], head[j + 6], head[j + 7]]) as usize;
                if step == 0 {
                    break;
                }
                j += 8 + step;
            }
        }
        if len == 0 {
            break;
        }
        i += 8 + len;
    }
    None
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

fn artifact_kind(path: &Path) -> String {
    let lower = path.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
    if lower.contains("sculta") {
        "sculta".to_string()
    } else if lower.contains("blender") || lower.contains("forge3d") {
        "blender".to_string()
    } else if lower.contains("video") || lower.contains("short") || lower.contains("clip") {
        "video".to_string()
    } else {
        "other".to_string()
    }
}

fn is_artifact_file(path: &Path) -> bool {
    matches!(
        extension(path).as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "mp4" | "mov" | "webm" | "wav"
            | "mp3" | "m4a" | "glb" | "gltf" | "fbx" | "blend" | "obj" | "srt" | "vtt" | "md"
    )
}

fn rel_string(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// 递归收集文件（不跟随符号链接、不读 manifest 自身、不碰隐藏目录）。
fn collect_files(root: &Path, recursive: bool) -> Vec<PathBuf> {
    fn walk(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == MANIFEST_NAME {
                continue;
            }
            if path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                if recursive {
                    walk(&path, recursive, out);
                }
            } else if path.is_file() && is_artifact_file(&path) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, recursive, &mut out);
    out.sort();
    out.truncate(SCAN_LIMIT);
    out
}

/// 扫描目录并生成清单对象（不写盘；写盘由 `build_manifest` 负责）。
pub fn scan_manifest(root: &Path, options: &ManifestOptions) -> Result<ArtifactManifest, String> {
    if !root.is_dir() {
        return Err(format!(
            "产物目录不存在或不是文件夹：{}。请先在 Blender / Sculta / 短视频工具里导出，或重新选择目录。",
            root.display()
        ));
    }
    let mut files = Vec::new();
    for path in collect_files(root, options.recursive) {
        let meta = std::fs::metadata(&path)
            .map_err(|e| format!("读取文件「{}」信息失败：{}", path.display(), e))?;
        if meta.len() > MAX_FILE_BYTES {
            return Err(format!(
                "文件「{}」超过 512 MB，本地哈希太慢：请拆分后重试。",
                path.display()
            ));
        }
        let head = read_head(&path, 64 * 1024);
        let ext = extension(&path);
        let size = match ext.as_str() {
            "png" => png_size(&head),
            "jpg" | "jpeg" => jpeg_size(&head),
            "webp" => webp_size(&head),
            _ => None,
        };
        let (width, height) = match size {
            Some((w, h)) => (Some(w), Some(h)),
            None => (None, None),
        };
        let duration = match ext.as_str() {
            "mp4" | "mov" | "m4a" => mp4_duration(&path, &head),
            "wav" => wav_duration(&head),
            _ => None,
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        files.push(ArtifactEntry {
            path: rel_string(root, &path),
            name,
            kind: artifact_kind(&path),
            bytes: meta.len(),
            sha256: sha256_file(&path)?,
            width,
            height,
            duration_seconds: duration,
            note: String::new(),
        });
    }
    if files.is_empty() {
        return Err(format!(
            "目录「{}」里没有找到支持的产物文件（图片 / 视频 / 音频 / 模型 / 字幕）。请确认选的是导出目录。",
            root.display()
        ));
    }
    Ok(ArtifactManifest {
        generator: GENERATOR.to_string(),
        version: 1,
        generated_at: now_iso(),
        label: options.label.trim().to_string(),
        root: root.to_string_lossy().to_string(),
        files,
        local_only: true,
        note: "全部字段本机计算；清单不含令牌 / 网络地址。".to_string(),
    })
}

/// 生成并写入 `manifest.json`。只覆盖 Forge 自己生成的清单。
pub fn build_manifest(root: &Path, options: &ManifestOptions) -> Result<ArtifactManifest, String> {
    let manifest_path = root.join(MANIFEST_NAME);
    if manifest_path.exists() {
        let text = std::fs::read_to_string(&manifest_path).map_err(|e| {
            format!(
                "读到已有 manifest.json 但无法解析内容（{}）：{}. 请另选目录或先备份该文件，Forge 不会覆盖用户手写文件。",
                manifest_path.display(),
                e
            )
        })?;
        if let Ok(old) = serde_json::from_str::<ArtifactManifest>(&text) {
            if !old.is_forge_generated() {
                return Err(format!(
                    "目录里的 manifest.json 不是 Forge 生成的：{}。为免覆盖你的文件，请换一个目录。",
                    manifest_path.display()
                ));
            }
        } else {
            return Err(format!(
                "目录里的 manifest.json 不是可识别的 Forge 清单：{}。为免覆盖你的文件，请换一个目录。",
                manifest_path.display()
            ));
        }
    }
    let manifest = scan_manifest(root, options)?;
    let text = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("整理清单内容失败：{}", e))?;
    std::fs::write(&manifest_path, text).map_err(|e| {
        format!(
            "写入清单失败（{}）：{}。请检查该目录是否可写。",
            manifest_path.display(),
            e
        )
    })?;
    Ok(manifest)
}

/// 读取本机清单：没有就返回 None。
pub fn load_manifest(root: &Path, manifest_path: Option<&str>) -> Result<Option<(PathBuf, ArtifactManifest)>, String> {
    let candidate = if let Some(p) = manifest_path.filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(p.trim());
        if p.is_absolute() { p } else { root.join(p) }
    } else {
        root.join(MANIFEST_NAME)
    };
    if !candidate.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&candidate).map_err(|e| {
        format!("读取清单失败（{}）：{}。请确认文件可读。", candidate.display(), e)
    })?;
    let manifest: ArtifactManifest = serde_json::from_str(&text).map_err(|e| {
        format!(
            "清单格式不对（{}）：{}。请重新生成清单后再质检。",
            candidate.display(),
            e
        )
    })?;
    Ok(Some((candidate, manifest)))
}

/// 相对路径安全校验：清单里的 path 不能越出被质检的根目录。
fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim().replace('\\', "/");
    if rel.is_empty() || rel.starts_with('/') || rel.contains(':') {
        return None;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| *p == ".." || p.is_empty() && parts.len() > 1) {
        return None;
    }
    let joined = root.join(parts.join("/"));
    let root_canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    // macOS 上 /var 与 /private/var 必须 canonicalize 再比较；文件已缺失时
    // 退而校验其父目录，否则「缺失」会被误判成「路径越界」。
    let check_path = if joined.exists() {
        joined.clone()
    } else {
        joined.parent().unwrap_or(&joined).to_path_buf()
    };
    let joined_canonical = check_path.canonicalize().unwrap_or_else(|_| check_path.clone());
    if !joined_canonical.starts_with(&root_canonical) {
        return None;
    }
    Some(joined)
}

/// 一致性自检：清单里每条都核大小、哈希、规格；目录里新增文件单独列出但不算错误。
pub fn verify_manifest(root: &Path, manifest_path: Option<&str>) -> Result<VerifyReport, String> {
    if !root.is_dir() {
        return Err(format!("产物目录不存在：{}。请重新选择导出目录。", root.display()));
    }
    let (path, manifest) = load_manifest(root, manifest_path)?.ok_or_else(|| {
        format!(
            "目录「{}」里还没有 manifest.json：请先在「本地产物清单」页点「生成清单」。",
            root.display()
        )
    })?;
    let mut report = VerifyReport {
        manifest_path: path.to_string_lossy().to_string(),
        generated_at: now_iso(),
        local_only: true,
        ..Default::default()
    };
    let mut recorded: Vec<String> = Vec::new();
    for entry in &manifest.files {
        report.checked += 1;
        recorded.push(entry.path.clone());
        let Some(actual) = safe_join(root, &entry.path) else {
            report.mismatch += 1;
            report.issues.push(VerifyIssue {
                level: "error".into(),
                kind: "unsafe-path".into(),
                path: entry.path.clone(),
                detail: "清单中的路径指向目录外，已拒绝访问。".into(),
                hint: "请重新生成清单；不要手工编辑 manifest.json 里的 path。".into(),
            });
            report.files.push(VerifyEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                kind: entry.kind.clone(),
                status: "异常".into(),
                expected_bytes: entry.bytes,
                actual_bytes: 0,
                expected_sha256: entry.sha256.clone(),
                width: entry.width,
                height: entry.height,
                duration_seconds: entry.duration_seconds,
                detail: "路径越界".into(),
            });
            continue;
        };
        if !actual.is_file() {
            report.missing += 1;
            report.issues.push(VerifyIssue {
                level: "error".into(),
                kind: "missing".into(),
                path: entry.path.clone(),
                detail: "清单记录的文件已不在原位置。".into(),
                hint: "重新导出该产物，或点「刷新清单」记录当前文件。".into(),
            });
            report.files.push(VerifyEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                kind: entry.kind.clone(),
                status: "缺失".into(),
                expected_bytes: entry.bytes,
                actual_bytes: 0,
                expected_sha256: entry.sha256.clone(),
                width: entry.width,
                height: entry.height,
                duration_seconds: entry.duration_seconds,
                detail: "文件不存在".into(),
            });
            continue;
        }
        let meta = std::fs::metadata(&actual).map_err(|e| {
            format!("读取文件信息失败（{}）：{}", actual.display(), e)
        })?;
        let hash = sha256_file(&actual)?;
        let head = read_head(&actual, 64 * 1024);
        let ext = extension(&actual);
        let size = match ext.as_str() {
            "png" => png_size(&head),
            "jpg" | "jpeg" => jpeg_size(&head),
            "webp" => webp_size(&head),
            _ => None,
        };
        let duration = match ext.as_str() {
            "mp4" | "mov" | "m4a" => mp4_duration(&actual, &head),
            "wav" => wav_duration(&head),
            _ => None,
        };
        let mut problems: Vec<String> = Vec::new();
        let mut status = "一致".to_string();
        if meta.len() != entry.bytes {
            problems.push(format!("大小 {} → {} 字节", entry.bytes, meta.len()));
        }
        if hash != entry.sha256 {
            problems.push("SHA-256 不一致（文件已改动或损坏）".to_string());
        }
        if size.is_some() && entry.width.is_some() && size != Some((entry.width.unwrap_or(0), entry.height.unwrap_or(0))) {
            problems.push(format!(
                "分辨率 {}×{} → {}×{}",
                entry.width.unwrap_or(0),
                entry.height.unwrap_or(0),
                size.map(|s| s.0).unwrap_or(0),
                size.map(|s| s.1).unwrap_or(0)
            ));
        }
        if duration.is_some() && entry.duration_seconds.is_some() {
            let expected = entry.duration_seconds.unwrap_or(0.0);
            let actual_d = duration.unwrap_or(0.0);
            if (expected - actual_d).abs() > 0.2 {
                problems.push(format!("时长 {:.2}s → {:.2}s", expected, actual_d));
            }
        }
        if problems.is_empty() {
            report.files.push(VerifyEntry {
                path: entry.path.clone(),
                name: entry.name.clone(),
                kind: entry.kind.clone(),
                status: status.clone(),
                expected_bytes: entry.bytes,
                actual_bytes: meta.len(),
                expected_sha256: entry.sha256.clone(),
                width: size.map(|s| s.0),
                height: size.map(|s| s.1),
                duration_seconds: duration,
                detail: "哈希 / 大小 / 规格均一致".into(),
            });
            continue;
        }
        let corrupted = problems.iter().any(|p| p.contains("SHA-256") || p.contains("大小"));
        if corrupted {
            report.corrupted += 1;
            status = "损坏".into();
        } else {
            report.mismatch += 1;
            status = "规格不一致".into();
        }
        report.issues.push(VerifyIssue {
            level: "error".into(),
            kind: if corrupted { "corrupted" } else { "spec" }.into(),
            path: entry.path.clone(),
            detail: problems.join("；"),
            hint: if corrupted {
                "重新导出该产物并重新生成清单；不要直接用旧文件交付。".into()
            } else {
                "规格与清单不符：确认导出参数（分辨率 / 时长）后重新生成清单。".into()
            },
        });
        report.files.push(VerifyEntry {
            path: entry.path.clone(),
            name: entry.name.clone(),
            kind: entry.kind.clone(),
            status,
            expected_bytes: entry.bytes,
            actual_bytes: meta.len(),
            expected_sha256: entry.sha256.clone(),
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
            duration_seconds: duration,
            detail: problems.join("；"),
        });
    }
    // 目录里新增但清单未记录的文件：只提示，不判错（不删除任何文件）。
    for path in collect_files(root, true) {
        let rel = rel_string(root, &path);
        if !recorded.contains(&rel) {
            report.issues.push(VerifyIssue {
                level: "warn".into(),
                kind: "unlisted".into(),
                path: rel.clone(),
                detail: "目录里有新文件未记入清单。".into(),
                hint: "确认无误后点「刷新清单」把它纳入记录；Forge 不会删除它。".into(),
            });
        }
    }
    let errors = report.missing + report.corrupted + report.mismatch;
    report.ok = errors == 0;
    report.headline = if errors == 0 {
        format!("一致：{} 个产物全部通过本地自检（{} 条提示）", report.checked, report.issues.len())
    } else {
        format!(
            "发现 {} 处问题：缺失 {} / 损坏 {} / 规格不一致 {}，共检查 {} 个产物",
            errors, report.missing, report.corrupted, report.mismatch, report.checked
        )
    };
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256(b"hello world"),
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
    }

    #[test]
    fn stream_hash_matches_oneshot_across_block_boundaries() {
        let data: Vec<u8> = (0..5000).map(|i| (i % 251) as u8).collect();
        let mut stream = Sha256Stream::new();
        for chunk in data.chunks(37) {
            stream.update(chunk);
        }
        assert_eq!(stream.finish(), sha256(&data));
    }

    #[test]
    fn parses_png_jpeg_webp_dimensions_and_wav_duration() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((1920, 1080)));
        let mut jpeg = vec![0xff, 0xd8];
        jpeg.extend_from_slice(&[0xff, 0xc0, 0, 11, 8]);
        jpeg.extend_from_slice(&720u16.to_be_bytes());
        jpeg.extend_from_slice(&1280u16.to_be_bytes());
        jpeg.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 1]);
        assert_eq!(jpeg_size(&jpeg), Some((1280, 720)));
        let mut webp = b"RIFF0000WEBPVP8X".to_vec();
        webp.extend_from_slice(&[0; 8]);
        webp.extend_from_slice(&[39, 0, 0]);
        webp.extend_from_slice(&[15, 0, 0]);
        assert_eq!(webp_size(&webp), Some((40, 16)));
        let mut wav = b"RIFF0000WAVEfmt ".to_vec();
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&[1, 0, 2, 0]);
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&176400u32.to_le_bytes());
        wav.extend_from_slice(&[4, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&441000u32.to_le_bytes());
        assert_eq!(wav_duration(&wav), Some(2.5));
    }

    #[test]
    fn manifest_generation_and_missing_detection_with_temp_files() {
        let root = std::env::temp_dir().join(format!(
            "forge-artifact-manifest-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(root.join("blender")).unwrap();
        let img = root.join("blender").join("frame.png");
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0, 0, 0, 13]);
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&64u32.to_be_bytes());
        png.extend_from_slice(&32u32.to_be_bytes());
        png.extend_from_slice(&[0; 16]);
        std::fs::write(&img, &png).unwrap();
        let report_file = root.join("notes.md");
        std::fs::write(&report_file, "hello forge").unwrap();

        let manifest = build_manifest(
            &root,
            &ManifestOptions {
                label: "测试产物".into(),
                recursive: true,
            },
        )
        .unwrap();
        assert_eq!(manifest.files.len(), 2);
        assert!(manifest.files.iter().any(|f| f.path == "blender/frame.png"
            && f.width == Some(64)
            && f.height == Some(32)));
        assert!(root.join(MANIFEST_NAME).exists());

        let ok = verify_manifest(&root, None).unwrap();
        assert!(ok.ok, "{}", ok.headline);
        assert_eq!(ok.checked, 2);

        std::fs::write(&img, b"corrupted").unwrap();
        let bad = verify_manifest(&root, None).unwrap();
        assert!(!bad.ok);
        assert_eq!(bad.corrupted, 1);
        assert!(bad.issues.iter().any(|i| i.kind == "corrupted"
            && i.path == "blender/frame.png"
            && i.detail.contains("SHA-256")));

        std::fs::remove_file(&img).unwrap();
        let missing = verify_manifest(&root, None).unwrap();
        assert_eq!(missing.missing, 1);
        assert!(missing.issues.iter().any(|i| i.kind == "missing"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn refuses_to_overwrite_user_manifest_and_rejects_unsafe_path() {
        let root = std::env::temp_dir().join(format!(
            "forge-artifact-manifest-user-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.png"), b"data").unwrap();
        std::fs::write(root.join(MANIFEST_NAME), r#"{"files":[]}"#).unwrap();
        let err = build_manifest(&root, &ManifestOptions::default()).unwrap_err();
        assert!(err.contains("不是 Forge 生成") || err.contains("不是可识别的 Forge 清单"));

        // Forge 清单里塞越界路径，质检必须拒绝而不是读用户上层文件。
        let manifest = ArtifactManifest {
            generator: GENERATOR.to_string(),
            version: 1,
            generated_at: now_iso(),
            label: String::new(),
            root: root.to_string_lossy().to_string(),
            files: vec![ArtifactEntry {
                path: "../secret.txt".into(),
                bytes: 1,
                ..Default::default()
            }],
            local_only: true,
            note: String::new(),
        };
        std::fs::write(
            root.join(MANIFEST_NAME),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        let report = verify_manifest(&root, None).unwrap();
        assert!(!report.ok);
        assert!(report.issues.iter().any(|i| i.kind == "unsafe-path"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
