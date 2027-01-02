//! 封装包读取：ZIP 目录解析、FOMOD `ModuleConfig.xml` 解析与默认选项计算。
//!
//! 约束：
//! - 零外部依赖、无 unsafe；只读取内存字节，不进行 IO；
//! - 实际解包由上层调用系统工具完成，解包前后都必须使用本模块的路径校验；
//! - 不解析 BSA/BA2。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::fomod::{
    validate_install_path, Dependency, DependencyOperator, FileState, GroupType, InstallFile,
    InstallStep, InstallType, ModuleConfig, Plugin, PluginType, TypeDescriptor, TypePattern,
};

/// ZIP 中央目录中的一条记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntryInfo {
    pub name: String,
    pub is_dir: bool,
    pub method: u16,
    pub flags: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub local_header_offset: u64,
}

/// 校验封装包内相对路径：拒绝绝对路径、盘符、`..`、控制字符。
pub fn validate_archive_entry_path(name: &str) -> Result<(), String> {
    let normalized = name.replace('\\', "/");
    if normalized.is_empty() {
        return Err("封装包内存在空路径".to_owned());
    }
    validate_install_path(&normalized, false)
        .map_err(|e| format!("封装包内路径不安全（{name:?}）：{e}"))?;
    if normalized.split('/').any(|seg| seg == ".") {
        return Err(format!("封装包内路径包含当前目录段：{name:?}"));
    }
    if normalized.ends_with('/') && normalized.trim_matches('/').is_empty() {
        return Err(format!("封装包内存在非法根目录项：{name:?}"));
    }
    Ok(())
}

/// 规范化封装包条目路径：反斜杠转正斜杠并去掉尾部斜杠。
pub fn normalize_archive_entry_name(name: &str) -> String {
    name.replace('\\', "/").trim_end_matches('/').to_owned()
}

/// 把封装包相对条目名安全映射到目标目录下（拒绝绝对路径、盘符与上级目录）。
pub fn archive_entry_dest_path(dest: &Path, entry_name: &str) -> Result<PathBuf, String> {
    let trimmed = entry_name.trim_end_matches(['/', '\\']);
    validate_archive_entry_path(trimmed)?;
    let normalized = trimmed.replace('\\', "/");
    let mut result = dest.to_path_buf();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(format!("封装包内路径不安全（{entry_name:?}）：包含上级目录"));
        }
        result.push(segment);
    }
    Ok(result)
}

/// 判断条目是否命中 FOMOD 选择性解压模式；空模式表示全部条目。
pub fn archive_entry_matches_patterns(name: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    patterns.iter().any(|pattern| {
        let pattern = pattern.trim_matches('/');
        if pattern.is_empty() {
            return true;
        }
        let Some(prefix) = name.get(..pattern.len()) else {
            return false;
        };
        if !prefix.eq_ignore_ascii_case(pattern) {
            return false;
        }
        name.len() == pattern.len() || name.as_bytes().get(pattern.len()) == Some(&b'/')
    })
}

/// 读取 ZIP 中央目录（支持 stored=0 / deflate=8、ZIP64 封装包与条目，不支持加密与分卷）。
pub fn list_zip(bytes: &[u8]) -> Result<Vec<ZipEntryInfo>, String> {
    if bytes.len() < 22 {
        return Err("不是有效的 ZIP 文件（长度不足）".to_owned());
    }
    // 从文件尾部向前寻找 EOCD（0x06054b50），最多 65535 字节注释。
    let min_pos = bytes.len().saturating_sub(22 + 65535);
    let mut eocd_pos = None;
    let mut i = bytes.len() - 22;
    loop {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment_len = u16_le(bytes, i + 20) as usize;
            if i + 22 + comment_len == bytes.len() {
                eocd_pos = Some(i);
                break;
            }
        }
        if i == min_pos {
            break;
        }
        i -= 1;
    }
    let eocd = eocd_pos.ok_or_else(|| "不是有效的 ZIP 文件（未找到中央目录结尾）".to_owned())?;
    let disk = u16_le(bytes, eocd + 4);
    let cd_disk = u16_le(bytes, eocd + 6);
    let entries_disk = u16_le(bytes, eocd + 8);
    let entries_total = u16_le(bytes, eocd + 10);
    let mut cd_size = u32_le(bytes, eocd + 12) as u64;
    let mut cd_offset = u32_le(bytes, eocd + 16) as u64;
    let mut entries = entries_total as usize;
    if disk != 0 || cd_disk != 0 || entries_disk != entries_total {
        return Err("不支持分卷 ZIP 封装包".to_owned());
    }
    if entries_total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        let rec = zip64_record_from_tail(bytes, eocd)?;
        if rec.disk != 0 || rec.cd_disk != 0 || rec.entries_disk != rec.entries_total {
            return Err("不支持分卷 ZIP 封装包".to_owned());
        }
        if rec.entries_total > 100_000 {
            return Err("ZIP 条目数量异常（超过 100000）".to_owned());
        }
        entries = rec.entries_total as usize;
        cd_size = rec.cd_size;
        cd_offset = rec.cd_offset;
    }
    let cd_off = usize::try_from(cd_offset).map_err(|_| "ZIP 中央目录偏移越界".to_owned())?;
    let cd_len = usize::try_from(cd_size).map_err(|_| "ZIP 中央目录大小越界".to_owned())?;
    if cd_off.checked_add(cd_len).is_none_or(|end| end > bytes.len()) {
        return Err("ZIP 中央目录越界".to_owned());
    }
    parse_zip_central_directory(&bytes[cd_off..cd_off + cd_len], entries)
}

/// 封装包摘要（用于“封装包”页只读列表）。
pub fn summarize_zip(bytes: &[u8]) -> Result<ZipSummary, String> {
    let entries = list_zip(bytes)?;
    Ok(summarize_zip_entries(&entries))
}

/// 由中央目录条目计算摘要（供上层只读 ZIP 中央目录、避免整包读入内存）。
pub fn summarize_zip_entries(entries: &[ZipEntryInfo]) -> ZipSummary {
    let file_count = entries.iter().filter(|e| !e.is_dir).count();
    let uncompressed_bytes: u64 = entries.iter().map(|e| e.uncompressed_size).sum();
    let has_fomod = entries
        .iter()
        .any(|e| is_module_config_path(&e.name));
    ZipSummary {
        file_count,
        uncompressed_bytes,
        has_fomod,
    }
}

/// 解析单独读取出来的 ZIP 中央目录字节（从 `cd_offset` 开始的 `cd_size` 字节）。
///
/// 校验规则与 [`list_zip`] 完全一致（stored/deflate、非加密、非分卷、支持 ZIP64、路径安全）。
/// 供上层使用 `Seek` 只读取 ZIP 尾部与中央目录，避免把数 GB 的封装包整体读入内存。
pub fn parse_zip_central_directory(
    cd: &[u8],
    entries_total: usize,
) -> Result<Vec<ZipEntryInfo>, String> {
    if entries_total > 100_000 {
        return Err("ZIP 条目数量异常（超过 100000）".to_owned());
    }
    let mut pos = 0usize;
    let end = cd.len();
    let mut out = Vec::with_capacity(entries_total);
    for _ in 0..entries_total {
        if pos + 46 > end || cd[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err("ZIP 中央目录记录损坏".to_owned());
        }
        let flags = u16_le(cd, pos + 8);
        let method = u16_le(cd, pos + 10);
        let crc32 = u32_le(cd, pos + 16);
        let mut compressed_size = u32_le(cd, pos + 20) as u64;
        let mut uncompressed_size = u32_le(cd, pos + 24) as u64;
        let disk_start = u16_le(cd, pos + 34);
        let mut local_header_offset = u32_le(cd, pos + 42) as u64;
        let name_len = u16_le(cd, pos + 28) as usize;
        let extra_len = u16_le(cd, pos + 30) as usize;
        let comment_len = u16_le(cd, pos + 32) as usize;
        let name_start = pos + 46;
        let name_end = name_start.checked_add(name_len).ok_or("ZIP 条目名长度溢出")?;
        let extra_end = name_end
            .checked_add(extra_len)
            .ok_or("ZIP 条目长度溢出")?;
        let next = extra_end
            .checked_add(comment_len)
            .ok_or("ZIP 条目长度溢出")?;
        if next > end {
            return Err("ZIP 条目头越界".to_owned());
        }
        if flags & 0x41 != 0 {
            return Err("不支持加密 ZIP 封装包".to_owned());
        }
        if disk_start != 0 && disk_start != 0xFFFF {
            return Err("不支持分卷 ZIP 封装包".to_owned());
        }
        if method != 0 && method != 8 {
            return Err(format!("不支持的 ZIP 压缩方式：{method}"));
        }
        let raw_name = &cd[name_start..name_end];
        let extra = &cd[name_end..extra_end];
        let name = if flags & 0x800 != 0 {
            String::from_utf8_lossy(raw_name).into_owned()
        } else if let Some(unicode_name) = unicode_path_extra_field(extra, raw_name) {
            unicode_name
        } else {
            match std::str::from_utf8(raw_name) {
                Ok(s) => s.to_owned(),
                Err(_) => raw_name.iter().map(|&b| b as char).collect(),
            }
        };
        let name = name.replace('\\', "/");
        validate_archive_entry_path(&name)?;
        let need_uncompressed = uncompressed_size == 0xFFFF_FFFF;
        let need_compressed = compressed_size == 0xFFFF_FFFF;
        let need_offset = local_header_offset == 0xFFFF_FFFF;
        if need_uncompressed || need_compressed || need_offset {
            let (u, c, o) = zip64_extra_fields(
                extra,
                need_uncompressed,
                need_compressed,
                need_offset,
            )?;
            if let Some(v) = u {
                uncompressed_size = v;
            }
            if let Some(v) = c {
                compressed_size = v;
            }
            if let Some(v) = o {
                local_header_offset = v;
            }
        }
        out.push(ZipEntryInfo {
            is_dir: name.ends_with('/'),
            name,
            method,
            flags,
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
        });
        pos = next;
    }
    Ok(out)
}

/// ZIP64 扩展信息记录（`0x00064b50`）关键字段。
struct Zip64Record {
    disk: u32,
    cd_disk: u32,
    entries_disk: u64,
    entries_total: u64,
    cd_size: u64,
    cd_offset: u64,
}

/// 从 ZIP64 EOCD 记录字节（起始为签名 `0x06064b50`）解析关键字段。
fn parse_zip64_record(buf: &[u8], pos: usize) -> Result<Zip64Record, String> {
    if pos + 56 > buf.len() || buf[pos..pos + 4] != [0x50, 0x4b, 0x06, 0x06] {
        return Err("ZIP64 中央目录结尾记录损坏".to_owned());
    }
    Ok(Zip64Record {
        disk: u32_le(buf, pos + 16),
        cd_disk: u32_le(buf, pos + 20),
        entries_disk: u64_le(buf, pos + 24),
        entries_total: u64_le(buf, pos + 32),
        cd_size: u64_le(buf, pos + 40),
        cd_offset: u64_le(buf, pos + 48),
    })
}

/// 在包含 EOCD 的字节缓冲中查找并解析 ZIP64 EOCD 记录（先找 locator，再定位记录）。
fn zip64_record_from_tail(buf: &[u8], eocd: usize) -> Result<Zip64Record, String> {
    if eocd < 20 || buf[eocd - 20..eocd - 16] != [0x50, 0x4b, 0x06, 0x07] {
        return Err("ZIP64 封装包缺少中央目录定位记录".to_owned());
    }
    let locator = eocd - 20;
    let rec_offset = u64_le(buf, locator + 8);
    let rec_disk = u32_le(buf, locator + 4);
    if rec_disk != 0 {
        return Err("不支持分卷 ZIP 封装包".to_owned());
    }
    let rec_pos = usize::try_from(rec_offset)
        .ok()
        .filter(|p| *p < locator)
        .filter(|p| *p + 56 <= buf.len() && buf[*p..*p + 4] == [0x50, 0x4b, 0x06, 0x06]);
    // 若调用方只传入了尾部片段（不含绝对偏移对应的位置），则向前回退查找记录签名。
    let rec_pos = match rec_pos {
        Some(p) => p,
        None => {
            let mut found = None;
            let mut i = locator.saturating_sub(4);
            loop {
                if buf[i..i + 4] == [0x50, 0x4b, 0x06, 0x06] {
                    found = Some(i);
                    break;
                }
                if i == 0 {
                    break;
                }
                i -= 1;
            }
            found.ok_or_else(|| "ZIP64 中央目录结尾记录缺失".to_owned())?
        }
    };
    parse_zip64_record(buf, rec_pos)
}

/// 从文件尾部 EOCD 字节解析 ZIP 摘要所需的定位信息：`(条目数, 中央目录偏移, 中央目录大小)`。
/// 支持 ZIP64（EOCD 字段为哨兵值时读取 ZIP64 记录）。
pub fn parse_zip_eocd(tail: &[u8]) -> Result<(usize, u64, u64), String> {
    if tail.len() < 22 {
        return Err("不是有效的 ZIP 文件（长度不足）".to_owned());
    }
    let mut eocd_pos = None;
    let mut i = tail.len() - 22;
    loop {
        if tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment_len = u16_le(tail, i + 20) as usize;
            if i + 22 + comment_len == tail.len() {
                eocd_pos = Some(i);
                break;
            }
        }
        if i == 0 {
            break;
        }
        i -= 1;
    }
    let eocd = eocd_pos.ok_or_else(|| "不是有效的 ZIP 文件（未找到中央目录结尾）".to_owned())?;
    let disk = u16_le(tail, eocd + 4);
    let cd_disk = u16_le(tail, eocd + 6);
    let entries_disk = u16_le(tail, eocd + 8);
    let entries_total = u16_le(tail, eocd + 10);
    let cd_size = u32_le(tail, eocd + 12) as u64;
    let cd_offset = u32_le(tail, eocd + 16) as u64;
    if disk != 0 || cd_disk != 0 || entries_disk != entries_total {
        return Err("不支持分卷 ZIP 封装包".to_owned());
    }
    if entries_total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        let rec = zip64_record_from_tail(tail, eocd)?;
        if rec.disk != 0 || rec.cd_disk != 0 || rec.entries_disk != rec.entries_total {
            return Err("不支持分卷 ZIP 封装包".to_owned());
        }
        let entries = usize::try_from(rec.entries_total)
            .map_err(|_| "ZIP 条目数量异常（超过 100000）".to_owned())?;
        if entries > 100_000 {
            return Err("ZIP 条目数量异常（超过 100000）".to_owned());
        }
        return Ok((entries, rec.cd_offset, rec.cd_size));
    }
    Ok((entries_total as usize, cd_offset, cd_size))
}

/// 标准 IEEE CRC-32（用于校验 Info-ZIP Unicode Path 扩展字段中的原始文件名摘要）。
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Info-ZIP Unicode Path 扩展字段（`0x7075`）：`version(1) + name_crc32(4) + UTF-8 文件名`。
/// 部分工具（尤其旧版 Info-ZIP / 中文 Windows 压缩软件）不设置通用标志 bit 11，仅通过该字段
/// 提供 UTF-8 文件名；摘要匹配原始文件名字节才采用，避免误用损坏/错配字段。
fn unicode_path_extra_field(extra: &[u8], raw_name: &[u8]) -> Option<String> {
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let id = u16_le(extra, pos);
        let len = u16_le(extra, pos + 2) as usize;
        let start = pos + 4;
        let end = start.checked_add(len)?;
        if end > extra.len() {
            break;
        }
        if id == 0x7075 && len >= 5 && extra[start] == 1 {
            let expected_crc = u32_le(extra, start + 1);
            if expected_crc == crc32_ieee(raw_name) {
                let utf8 = &extra[start + 5..end];
                if !utf8.is_empty() && std::str::from_utf8(utf8).is_ok() {
                    return Some(String::from_utf8_lossy(utf8).into_owned());
                }
            }
        }
        pos = end;
    }
    None
}

/// 解析条目扩展区内的 ZIP64 扩展字段（`0x0001`），按哨兵字段出现顺序读取。
fn zip64_extra_fields(
    extra: &[u8],
    need_uncompressed: bool,
    need_compressed: bool,
    need_offset: bool,
) -> Result<(Option<u64>, Option<u64>, Option<u64>), String> {
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let id = u16_le(extra, pos);
        let len = u16_le(extra, pos + 2) as usize;
        let data_start = pos + 4;
        let data_end = data_start
            .checked_add(len)
            .ok_or_else(|| "ZIP 扩展字段长度溢出".to_owned())?;
        if data_end > extra.len() {
            break;
        }
        if id == 0x0001 {
            let data = &extra[data_start..data_end];
            let mut at = 0usize;
            let mut next = |need: bool| -> Result<Option<u64>, String> {
                if !need {
                    return Ok(None);
                }
                if at + 8 > data.len() {
                    return Err("ZIP64 条目扩展信息不完整".to_owned());
                }
                let v = u64_le(data, at);
                at += 8;
                Ok(Some(v))
            };
            let uncompressed = next(need_uncompressed)?;
            let compressed = next(need_compressed)?;
            let offset = next(need_offset)?;
            return Ok((uncompressed, compressed, offset));
        }
        pos = data_end;
    }
    if need_uncompressed || need_compressed || need_offset {
        return Err("ZIP64 条目缺少扩展信息".to_owned());
    }
    Ok((None, None, None))
}

fn u64_le(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}

/// ZIP 摘要。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZipSummary {
    pub file_count: usize,
    pub uncompressed_bytes: u64,
    pub has_fomod: bool,
}

/// 判断条目是否为 FOMOD 配置：`.../fomod/moduleconfig.xml`（不区分大小写）。
pub fn is_module_config_path(path: &str) -> bool {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    p == "moduleconfig.xml" || p == "fomod/moduleconfig.xml" || p.ends_with("/fomod/moduleconfig.xml") || p.ends_with("/moduleconfig.xml")
}

fn u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

fn u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

// ---------------------------------------------------------------------------
// 轻量 XML 解析（只用于 FOMOD ModuleConfig.xml，无外部依赖）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct XmlNode {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<XmlNode>,
    text: String,
}

impl XmlNode {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> + 'a {
        self.children
            .iter()
            .filter(move |c| c.name.eq_ignore_ascii_case(name))
    }
    fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
    fn text_trim(&self) -> String {
        self.text.trim().to_owned()
    }
}

fn parse_xml(input: &str) -> Result<XmlNode, String> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let bytes = input.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlNode> = None;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                i += 1;
            }
            let text = decode_entities(&input[start..i]);
            if let Some(top) = stack.last_mut() {
                top.text.push_str(&text);
            }
            continue;
        }
        if input[i..].starts_with("<!--") {
            let end = input[i + 4..]
                .find("-->")
                .ok_or("XML 注释未闭合")?
                + i
                + 7;
            i = end;
            continue;
        }
        if input[i..].starts_with("<![CDATA[") {
            let end = input[i + 9..]
                .find("]]>")
                .ok_or("XML CDATA 未闭合")?
                + i
                + 12;
            let text = &input[i + 9..end - 3];
            if let Some(top) = stack.last_mut() {
                top.text.push_str(text);
            }
            i = end;
            continue;
        }
        if input[i..].starts_with("<?") {
            let end = input[i + 2..].find("?>").ok_or("XML 处理指令未闭合")? + i + 4;
            i = end;
            continue;
        }
        if input[i..].starts_with("<!") {
            let end = input[i + 2..].find('>').ok_or("XML 声明未闭合")? + i + 3;
            i = end;
            continue;
        }
        let gt = find_tag_end(input, i)?;
        let raw = input[i + 1..gt].trim();
        i = gt + 1;
        if raw.is_empty() {
            continue;
        }
        if let Some(rest) = raw.strip_prefix('/') {
            let close_name = rest.trim();
            let Some(node) = stack.pop() else {
                return Err(format!("XML 多余的结束标签：</{close_name}>"));
            };
            if !node.name.eq_ignore_ascii_case(close_name) {
                return Err(format!("XML 标签不匹配：<{}> 与 </{}>", node.name, close_name));
            }
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            } else if root.is_none() {
                root = Some(node);
            } else {
                return Err("XML 存在多个根节点".to_owned());
            }
            continue;
        }
        let self_closing = raw.ends_with('/');
        let raw = raw.trim_end_matches('/').trim();
        let mut parts = raw.splitn(2, char::is_whitespace);
        let name = parts.next().unwrap_or("").trim().to_owned();
        if name.is_empty() {
            return Err("XML 标签名为空".to_owned());
        }
        let attr_src = parts.next().unwrap_or("");
        let attrs = parse_attrs(attr_src)?;
        let node = XmlNode {
            name,
            attrs,
            children: Vec::new(),
            text: String::new(),
        };
        if self_closing {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            } else if root.is_none() {
                root = Some(node);
            } else {
                return Err("XML 存在多个根节点".to_owned());
            }
        } else {
            stack.push(node);
        }
    }
    if let Some(left) = stack.last() {
        return Err(format!("XML 标签未闭合：<{}>", left.name));
    }
    root.ok_or_else(|| "XML 为空".to_owned())
}

fn find_tag_end(input: &str, start: usize) -> Result<usize, String> {
    let bytes = input.as_bytes();
    let mut i = start + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    return Ok(i);
                }
            }
        }
        i += 1;
    }
    Err("XML 标签未闭合".to_owned())
}

fn parse_attrs(src: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let key = src[key_start..i].to_owned();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            return Err(format!("XML 属性缺少 '='：{key}"));
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            return Err(format!("XML 属性缺少引号：{key}"));
        }
        let q = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != q {
            i += 1;
        }
        if i >= bytes.len() {
            return Err(format!("XML 属性引号未闭合：{key}"));
        }
        let val = decode_entities(&src[val_start..i]);
        i += 1;
        out.push((key, val));
    }
    Ok(out)
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let rest = &s[idx + 1..];
        let Some(semi) = rest.find(';') else {
            out.push(c);
            continue;
        };
        if semi > 10 {
            out.push(c);
            continue;
        }
        let ent = &rest[..semi];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            for _ in 0..=semi {
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn xml_bool_attr(node: &XmlNode, key: &str) -> bool {
    node.attr(key)
        .map(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes"
            )
        })
        .unwrap_or(false)
}

fn parse_install_files(node: &XmlNode) -> Vec<InstallFile> {
    let mut out = Vec::new();
    for c in &node.children {
        let is_file = c.name.eq_ignore_ascii_case("file");
        let is_folder = c.name.eq_ignore_ascii_case("folder");
        if !is_file && !is_folder {
            continue;
        }
        let Some(src) = c.attr("source") else { continue };
        let dest = c.attr("destination").unwrap_or("");
        let mut file = if is_folder {
            InstallFile::folder(src, dest)
        } else {
            InstallFile::file(src, dest)
        };
        file.always_install = xml_bool_attr(c, "alwaysInstall");
        file.install_if_usable = xml_bool_attr(c, "installIfUsable");
        out.push(file);
    }
    out
}

fn parse_dependency_node(node: &XmlNode) -> Option<Dependency> {
    let name = node.name.to_ascii_lowercase();
    if name == "dependencies" || name == "conditionaldependencies" || name == "dependency" {
        let mut children = Vec::new();
        for c in &node.children {
            if let Some(dep) = parse_dependency_node(c) {
                if !dep.is_empty() {
                    children.push(dep);
                }
            }
        }
        if children.is_empty() {
            return None;
        }
        let op = node
            .attr("operator")
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_else(|| "and".to_owned());
        let operator = if op == "or" {
            DependencyOperator::Or
        } else {
            DependencyOperator::And
        };
        Some(Dependency::Composite { operator, children })
    } else if name == "filedependency" {
        // FOMOD 规范把路径写在 `file` 属性里；同时兼容旧式把路径作为节点文本的写法。
        let path = node
            .attr("file")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| node.text_trim());
        let state = node
            .attr("state")
            .and_then(FileState::from_xml_name)
            .unwrap_or(FileState::Active);
        Some(Dependency::File { path, state })
    } else if name == "flagdependency" {
        Some(Dependency::Flag {
            flag: node.attr("flag").unwrap_or("").trim().to_owned(),
            value: node.attr("value").unwrap_or("").to_owned(),
        })
    } else {
        None
    }
}

fn parse_dependency_wrapper(node: &XmlNode) -> Option<Dependency> {
    for c in &node.children {
        let lower = c.name.to_ascii_lowercase();
        if lower == "dependencies" || lower == "dependency" {
            if let Some(d) = parse_dependency_node(c) {
                return Some(d);
            }
        } else if lower == "filedependency" || lower == "flagdependency" {
            let mut deps = Vec::new();
            for x in &node.children {
                if let Some(d) = parse_dependency_node(x) {
                    deps.push(d);
                }
            }
            return Some(Dependency::Composite {
                operator: DependencyOperator::And,
                children: deps,
            });
        }
    }
    None
}

fn parse_pattern_node(node: &XmlNode) -> Option<TypePattern> {
    let kind = node
        .child("type")
        .and_then(|t| t.attr("name"))
        .and_then(PluginType::from_xml_name)?;
    let dependency = parse_dependency_wrapper(node)?;
    Some(TypePattern { kind, dependency })
}

fn parse_patterns_in(container: &XmlNode) -> Vec<TypePattern> {
    let mut out = Vec::new();
    for c in &container.children {
        let lower = c.name.to_ascii_lowercase();
        if lower == "pattern" {
            if let Some(p) = parse_pattern_node(c) {
                out.push(p);
            }
        } else if lower == "patterns" || lower == "patterndependencies" {
            // 规范为 `<patterns><pattern>`；少数旧 FOMOD 直接写 `<patternDependencies>`。
            if lower == "patterns" {
                for p in &c.children {
                    if p.name.eq_ignore_ascii_case("pattern") {
                        if let Some(parsed) = parse_pattern_node(p) {
                            out.push(parsed);
                        }
                    }
                }
            }
        }
    }
    out
}

fn parse_type_descriptor(node: &XmlNode) -> TypeDescriptor {
    let mut kind: Option<PluginType> = None;
    for c in node.children_named("type") {
        if let Some(k) = c.attr("name").and_then(PluginType::from_xml_name) {
            kind = Some(k);
            break;
        }
    }
    let mut patterns = Vec::new();
    // 真实 FOMOD 常用 `<dependencyType><defaultType name="..."/><patterns><pattern>...`：
    // defaultType 是默认类型；patterns 中首个依赖满足的 pattern 决定实际类型（如自动识别游戏版本/主模组）。
    if let Some(dt) = node.child("dependencyType") {
        if kind.is_none() {
            if let Some(def) = dt
                .child("defaultType")
                .and_then(|d| d.attr("name"))
                .and_then(PluginType::from_xml_name)
            {
                kind = Some(def);
            }
        }
        patterns = parse_patterns_in(dt);
    }
    let dependency = parse_dependency_wrapper(node);
    TypeDescriptor {
        kind: kind.unwrap_or(PluginType::Optional),
        dependency,
        patterns,
    }
}

fn parse_plugin(node: &XmlNode) -> Plugin {
    let mut plugin = Plugin::new(node.attr("name").unwrap_or("").trim());
    if let Some(d) = node.child("description") {
        plugin.description = d.text_trim();
    }
    if let Some(img) = node
        .child("image")
        .and_then(|n| n.attr("path").or_else(|| n.attr("source")))
    {
        plugin.image = Some(img.to_owned());
    }
    if let Some(td) = node.child("typeDescriptor") {
        plugin.type_descriptor = parse_type_descriptor(td);
    }
    if let Some(flags) = node.child("conditionFlags") {
        for f in flags.children_named("flag") {
            if let Some(name) = f.attr("name") {
                plugin
                    .condition_flags
                    .push((name.to_owned(), f.text_trim()));
            }
        }
    }
    if let Some(files) = node.child("files") {
        plugin.files = parse_install_files(files);
    }
    plugin
}

fn parse_step(node: &XmlNode) -> InstallStep {
    let mut step = InstallStep::new(node.attr("name").unwrap_or("").trim());
    if let Some(vis) = node.child("visible") {
        step.visible = parse_dependency_wrapper(vis);
    }
    // FOMOD 规范的容器名是 `optionalFileGroups`；旧版/测试夹具使用 `groups`，两者都接受，
    // 也兼容 `<installStep>` 下直接放 `<group>` 的变体。
    let groups_node = node
        .child("optionalFileGroups")
        .or_else(|| node.child("groups"));
    let mut group_nodes: Vec<&XmlNode> = Vec::new();
    if let Some(container) = groups_node {
        group_nodes.extend(container.children_named("group"));
    } else {
        group_nodes.extend(node.children_named("group"));
    }
    for g in group_nodes {
        let group_type = g
            .attr("type")
            .and_then(GroupType::from_xml_name)
            .unwrap_or(GroupType::SelectAny);
        let mut group = crate::fomod::Group::new(g.attr("name").unwrap_or("").trim(), group_type);
        if let Some(plugins) = g.child("plugins") {
            for p in plugins.children_named("plugin") {
                group.plugins.push(parse_plugin(p));
            }
        }
        step.groups.push(group);
    }
    step
}

/// 解析 FOMOD `ModuleConfig.xml` 文本为模型（不校验路径；调用方需 `validate()`）。
pub fn parse_module_config(xml: &str) -> Result<ModuleConfig, String> {
    let root = parse_xml(xml)?;
    // FOMOD 规范（ModConfig 5.0）的根元素是 `<config>`；同时兼容 `<ModuleConfig>` 测试/旧写法。
    if !root.name.eq_ignore_ascii_case("config") && !root.name.eq_ignore_ascii_case("ModuleConfig") {
        return Err(format!("FOMOD 根节点不是 config/ModuleConfig：<{}>", root.name));
    }
    let mut cfg = ModuleConfig::new(
        &root
            .child("moduleName")
            .map(|n| n.text_trim())
            .unwrap_or_default(),
    );
    if let Some(img) = root.child("moduleImage") {
        cfg.module_image = img.attr("path").map(|s| s.to_owned());
    }
    if let Some(dep) = root.child("moduleDependencies") {
        cfg.module_dependencies = parse_dependency_wrapper(dep);
    }
    if let Some(req) = root.child("requiredInstallFiles") {
        cfg.required_install_files = parse_install_files(req);
    }
    if let Some(steps) = root.child("installSteps") {
        for s in steps.children_named("installStep") {
            cfg.install_steps.push(parse_step(s));
        }
    }
    if let Some(cond) = root.child("conditionalFileInstalls") {
        for patterns in cond.children_named("patterns") {
            for p in patterns.children_named("pattern") {
                let files = p
                    .child("files")
                    .map(parse_install_files)
                    .unwrap_or_default();
                let condition = p.child("patternDependencies").and_then(parse_dependency_wrapper);
                cfg.conditional_file_installs
                    .push(InstallType::new(files, condition));
            }
        }
    }
    Ok(cfg)
}

// ---------------------------------------------------------------------------
// FOMOD 默认选择计算
// ---------------------------------------------------------------------------

/// 默认选择结果（用于安装预览与落盘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FomodSelection {
    /// 与 `install_steps/group/plugin` 对齐的选中状态。
    pub selected: Vec<Vec<Vec<bool>>>,
    /// 默认选中的 FOMOD 选项名（按步骤/组顺序，便于预览）。
    pub selected_names: Vec<Vec<String>>,
    /// 生效的 condition flags。
    pub flags: BTreeMap<String, String>,
    /// 最终需要安装的文件列表（required + 选项 + condition）。
    pub files: Vec<InstallFile>,
}

fn dependency_holds(
    dep: &Dependency,
    flags: &BTreeMap<String, String>,
    existing_files: &std::collections::BTreeSet<String>,
) -> bool {
    match dep {
        Dependency::Composite { operator, children } => match operator {
            DependencyOperator::And => children
                .iter()
                .all(|c| dependency_holds(c, flags, existing_files)),
            DependencyOperator::Or => children
                .iter()
                .any(|c| dependency_holds(c, flags, existing_files)),
        },
        Dependency::Flag { flag, value } => flags.get(flag).is_some_and(|v| v == value),
        Dependency::File { path, state } => {
            let exists = existing_files.contains(&path.replace('\\', "/").to_ascii_lowercase());
            match state {
                FileState::Active => exists,
                FileState::Inactive => !exists,
                FileState::Missing => !exists,
            }
        }
    }
}

/// 模块级 `moduleDependencies` 是否满足（仅依赖当前虚拟 Data 可见文件；无法满足时阻止安装）。
pub fn module_dependencies_hold(
    cfg: &ModuleConfig,
    existing_files: &std::collections::BTreeSet<String>,
) -> bool {
    cfg.module_dependencies
        .as_ref()
        .is_none_or(|dep| dependency_holds(dep, &BTreeMap::new(), existing_files))
}

fn push_unique_install_file(files: &mut Vec<InstallFile>, file: &InstallFile) {
    let duplicated = files.iter().any(|f| {
        f.is_folder == file.is_folder
            && f.source.eq_ignore_ascii_case(&file.source)
            && f.destination.eq_ignore_ascii_case(&file.destination)
    });
    if !duplicated {
        files.push(file.clone());
    }
}

/// 某选项在给定类型下需要安装的文件：选中项全部安装；未选中项仅安装
/// `alwaysInstall` 或（非 `NotUsable` 且 `installIfUsable`）的条目。
fn include_plugin_files(
    plugin: &Plugin,
    kind: PluginType,
    selected: bool,
    files: &mut Vec<InstallFile>,
) {
    for file in &plugin.files {
        let include = selected
            || file.always_install
            || (file.install_if_usable && kind != PluginType::NotUsable);
        if include {
            push_unique_install_file(files, file);
        }
    }
}

/// 解析插件在给定 flags 与现有文件集合下的实际类型：
/// 直接 dependency 不满足 → `NotUsable`；否则按顺序取首个满足的 `dependencyType` pattern；
/// 都不满足时回退到默认 `kind`。
pub fn resolve_plugin_type(
    td: &TypeDescriptor,
    flags: &BTreeMap<String, String>,
    existing_files: &std::collections::BTreeSet<String>,
) -> PluginType {
    if let Some(dep) = &td.dependency {
        if !dependency_holds(dep, flags, existing_files) {
            return PluginType::NotUsable;
        }
    }
    for pat in &td.patterns {
        if dependency_holds(&pat.dependency, flags, existing_files) {
            return pat.kind;
        }
    }
    td.kind
}

fn usable_kind(
    td: &TypeDescriptor,
    flags: &BTreeMap<String, String>,
    existing_files: &std::collections::BTreeSet<String>,
) -> PluginType {
    resolve_plugin_type(td, flags, existing_files)
}

/// 计算 FOMOD 默认安装选择：
/// - Required 必选；Recommended 条件满足时默认选；
/// - SelectExactlyOne / SelectAtMostOne 取第一个可用（优先 Required/Recommended/Optional）；
/// - SelectAtLeastOne 选 Required+Recommended，若为空取第一个可用；
/// - SelectAll 全选可用项（含 Optional）；SelectAny 仅选 Required+Recommended；
/// - 不可见步骤仍保留全 false 的占位矩阵，保证 `selected` 与 `install_steps` 下标严格对齐；
/// - 支持文件级 `alwaysInstall` / `installIfUsable`，并按源路径+目标路径去重。
pub fn select_default(
    cfg: &ModuleConfig,
    existing_files: &std::collections::BTreeSet<String>,
) -> FomodSelection {
    let mut flags: BTreeMap<String, String> = BTreeMap::new();
    let mut files: Vec<InstallFile> = Vec::new();
    for file in &cfg.required_install_files {
        push_unique_install_file(&mut files, file);
    }
    let mut selected: Vec<Vec<Vec<bool>>> = Vec::new();
    let mut selected_names: Vec<Vec<String>> = Vec::new();

    for step in &cfg.install_steps {
        if let Some(vis) = &step.visible {
            if !dependency_holds(vis, &flags, existing_files) {
                selected.push(
                    step.groups
                        .iter()
                        .map(|g| vec![false; g.plugins.len()])
                        .collect(),
                );
                selected_names.push(Vec::new());
                continue;
            }
        }
        let mut step_sel: Vec<Vec<bool>> = Vec::new();
        let mut step_names: Vec<String> = Vec::new();
        for group in &step.groups {
            let kinds: Vec<PluginType> = group
                .plugins
                .iter()
                .map(|p| usable_kind(&p.type_descriptor, &flags, existing_files))
                .collect();
            let n = group.plugins.len();
            let mut pick = vec![false; n];
            let required: Vec<usize> = (0..n)
                .filter(|&i| kinds[i] == PluginType::Required)
                .collect();
            let recommended: Vec<usize> = (0..n)
                .filter(|&i| kinds[i] == PluginType::Recommended)
                .collect();
            let first_usable = (0..n)
                .find(|&i| !matches!(kinds[i], PluginType::NotUsable));
            match group.group_type {
                GroupType::SelectAll => {
                    for i in 0..n {
                        if !matches!(kinds[i], PluginType::NotUsable) {
                            pick[i] = true;
                        }
                    }
                }
                GroupType::SelectExactlyOne | GroupType::SelectAtMostOne => {
                    if let Some(&i) = required.first() {
                        pick[i] = true;
                    } else if let Some(&i) = recommended.first() {
                        pick[i] = true;
                    } else if let Some(i) = first_usable {
                        pick[i] = true;
                    }
                }
                GroupType::SelectAtLeastOne => {
                    for &i in &required {
                        pick[i] = true;
                    }
                    for &i in &recommended {
                        pick[i] = true;
                    }
                    if !pick.iter().any(|&b| b) {
                        if let Some(i) = first_usable {
                            pick[i] = true;
                        }
                    }
                }
                GroupType::SelectAny => {
                    for &i in &required {
                        pick[i] = true;
                    }
                    for &i in &recommended {
                        pick[i] = true;
                    }
                }
            }
            for (i, plugin) in group.plugins.iter().enumerate() {
                if pick[i] {
                    for (k, v) in &plugin.condition_flags {
                        flags.insert(k.clone(), v.clone());
                    }
                    step_names.push(plugin.name.clone());
                }
                include_plugin_files(plugin, kinds[i], pick[i], &mut files);
            }
            step_sel.push(pick);
        }
        selected.push(step_sel);
        selected_names.push(step_names);
    }

    for cond in &cfg.conditional_file_installs {
        let holds = cond
            .condition
            .as_ref()
            .is_none_or(|d| dependency_holds(d, &flags, existing_files));
        if holds {
            for file in &cond.files {
                push_unique_install_file(&mut files, file);
            }
        }
    }

    FomodSelection {
        selected,
        selected_names,
        flags,
        files,
    }
}

/// 依据显式勾选矩阵重算条件 flags 与最终文件列表（用于 FOMOD 预览中的选项切换）。
pub fn selection_from_matrix(
    cfg: &ModuleConfig,
    existing_files: &std::collections::BTreeSet<String>,
    matrix: &[Vec<Vec<bool>>],
) -> FomodSelection {
    let mut flags: BTreeMap<String, String> = BTreeMap::new();
    let mut files: Vec<InstallFile> = Vec::new();
    for file in &cfg.required_install_files {
        push_unique_install_file(&mut files, file);
    }
    let mut selected_names: Vec<Vec<String>> = Vec::new();
    let mut normalized: Vec<Vec<Vec<bool>>> = Vec::new();
    for (si, step) in cfg.install_steps.iter().enumerate() {
        if let Some(vis) = &step.visible {
            if !dependency_holds(vis, &flags, existing_files) {
                normalized.push(
                    step.groups
                        .iter()
                        .map(|g| vec![false; g.plugins.len()])
                        .collect(),
                );
                selected_names.push(Vec::new());
                continue;
            }
        }
        let mut step_names = Vec::new();
        let mut step_mat = Vec::new();
        for (gi, group) in step.groups.iter().enumerate() {
            let mut pick = matrix
                .get(si)
                .and_then(|s| s.get(gi))
                .cloned()
                .unwrap_or_else(|| vec![false; group.plugins.len()]);
            pick.resize(group.plugins.len(), false);
            for (i, plugin) in group.plugins.iter().enumerate() {
                let kind = usable_kind(&plugin.type_descriptor, &flags, existing_files);
                if pick[i] {
                    for (k, v) in &plugin.condition_flags {
                        flags.insert(k.clone(), v.clone());
                    }
                    step_names.push(plugin.name.clone());
                }
                include_plugin_files(plugin, kind, pick[i], &mut files);
            }
            step_mat.push(pick);
        }
        normalized.push(step_mat);
        selected_names.push(step_names);
    }
    for cond in &cfg.conditional_file_installs {
        let holds = cond
            .condition
            .as_ref()
            .is_none_or(|d| dependency_holds(d, &flags, existing_files));
        if holds {
            for file in &cond.files {
                push_unique_install_file(&mut files, file);
            }
        }
    }
    FomodSelection {
        selected: normalized,
        selected_names,
        flags,
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let crc = crc32(data);
            let offset = out.len() as u32;
            // local header
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x800u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // stored
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            // central
            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x800u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn zip64_central_directory_and_eocd_are_supported() {
        let data = b"zip64-payload";
        let name = "Data/Textures/big.dds";
        let mut bytes = Vec::new();
        // local header
        bytes.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        bytes.extend_from_slice(&45u16.to_le_bytes());
        bytes.extend_from_slice(&0x800u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        let crc = crc32(data);
        bytes.extend_from_slice(&crc.to_le_bytes());
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(data);
        let cd_offset = bytes.len() as u64;
        let mut central = Vec::new();
        central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        central.extend_from_slice(&45u16.to_le_bytes());
        central.extend_from_slice(&45u16.to_le_bytes());
        central.extend_from_slice(&0x800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        central.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        central.extend_from_slice(&1u16.to_le_bytes()); // ZIP64 extra id
        central.extend_from_slice(&16u16.to_le_bytes());
        central.extend_from_slice(&(data.len() as u64).to_le_bytes());
        central.extend_from_slice(&(data.len() as u64).to_le_bytes());
        let cd_size = central.len() as u64;
        bytes.extend_from_slice(&central);
        let rec_offset = bytes.len() as u64;
        bytes.extend_from_slice(&[0x50, 0x4b, 0x06, 0x06]);
        bytes.extend_from_slice(&44u64.to_le_bytes());
        bytes.extend_from_slice(&45u16.to_le_bytes());
        bytes.extend_from_slice(&45u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&cd_size.to_le_bytes());
        bytes.extend_from_slice(&cd_offset.to_le_bytes());
        bytes.extend_from_slice(&[0x50, 0x4b, 0x06, 0x07]);
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&rec_offset.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&0xFFFFu16.to_le_bytes());
        bytes.extend_from_slice(&0xFFFFu16.to_le_bytes());
        bytes.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        bytes.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        bytes.extend_from_slice(&0u16.to_le_bytes());

        let entries = list_zip(&bytes).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, name);
        assert_eq!(entries[0].uncompressed_size, data.len() as u64);
        assert_eq!(entries[0].compressed_size, data.len() as u64);
        let (n, off, size) = parse_zip_eocd(&bytes).unwrap();
        assert_eq!(n, 1);
        assert_eq!(off, cd_offset);
        assert_eq!(size, cd_size);
        let cd = &bytes[off as usize..(off + size) as usize];
        assert_eq!(parse_zip_central_directory(cd, n).unwrap(), entries);
        // 仅尾部片段（不含绝对偏移）也能通过向前搜索记录签名解析。
        let tail = &bytes[bytes.len() - 100..];
        let (tn, toff, tsize) = parse_zip_eocd(tail).unwrap();
        assert_eq!((tn, toff, tsize), (1, cd_offset, cd_size));
        let summary = summarize_zip(&bytes).unwrap();
        assert_eq!(summary.file_count, 1);
        assert_eq!(summary.uncompressed_bytes, data.len() as u64);
    }

    #[test]
    fn zip_listing_and_summary_read_central_directory() {
        let bytes = stored_zip(&[
            ("Data/Textures/a.dds", b"abc"),
            ("fomod/ModuleConfig.xml", b"<x/>"),
        ]);
        let entries = list_zip(&bytes).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "Data/Textures/a.dds");
        assert_eq!(entries[0].uncompressed_size, 3);
        let s = summarize_zip(&bytes).unwrap();
        assert_eq!(s.file_count, 2);
        assert_eq!(s.uncompressed_bytes, 7);
        assert!(s.has_fomod);
    }

    #[test]
    fn zip_listing_rejects_traversal_and_encrypted() {
        assert!(validate_archive_entry_path("../evil.txt").is_err());
        assert!(validate_archive_entry_path("/abs.txt").is_err());
        assert!(validate_archive_entry_path("C:/x.txt").is_err());
        assert!(validate_archive_entry_path("ok/sub/file.txt").is_ok());
        let mut bytes = stored_zip(&[("ok.txt", b"x")]);
        let n = bytes.len();
        // corrupt central flags (encrypted) in local central record: find central signature
        let pos = bytes
            .windows(4)
            .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
            .unwrap();
        bytes[pos + 8] |= 1;
        let _ = n;
        assert!(list_zip(&bytes).unwrap_err().contains("加密"));
    }

    const FOMOD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<ModuleConfig>
  <moduleName>Test Mod</moduleName>
  <moduleImage path="fomod/info.png"/>
  <requiredInstallFiles>
    <file source="core.esp" destination=""/>
  </requiredInstallFiles>
  <installSteps>
    <installStep name="Main">
      <groups>
        <group name="Texture" type="SelectExactlyOne">
          <plugins>
            <plugin name="1K">
              <description>Low res</description>
              <typeDescriptor><type name="Optional"/></typeDescriptor>
              <files><folder source="1k" destination="textures"/></files>
            </plugin>
            <plugin name="2K">
              <typeDescriptor><type name="Recommended"/></typeDescriptor>
              <conditionFlags><flag name="res">2k</flag></conditionFlags>
              <files><folder source="2k" destination="textures"/></files>
            </plugin>
          </plugins>
        </group>
      </groups>
    </installStep>
  </installSteps>
  <conditionalFileInstalls>
    <patterns>
      <pattern>
        <patternDependencies>
          <flagDependency flag="res" value="2k"/>
        </patternDependencies>
        <files><file source="extra.esp" destination=""/></files>
      </pattern>
    </patterns>
  </conditionalFileInstalls>
</ModuleConfig>"#;

    #[test]
    fn parse_fomod_xml_and_select_defaults() {
        let cfg = parse_module_config(FOMOD).unwrap();
        assert_eq!(cfg.module_name, "Test Mod");
        assert_eq!(cfg.required_install_files.len(), 1);
        assert_eq!(cfg.install_steps.len(), 1);
        assert_eq!(cfg.install_steps[0].groups[0].plugins.len(), 2);
        cfg.validate().unwrap();
        let sel = select_default(&cfg, &Default::default());
        assert_eq!(sel.selected_names, vec![vec!["2K".to_owned()]]);
        assert_eq!(sel.flags.get("res").map(String::as_str), Some("2k"));
        assert_eq!(sel.files.len(), 3);
        assert!(sel.files.iter().any(|f| f.source == "extra.esp"));
    }

    #[test]
    fn dependency_type_patterns_resolve_against_existing_files() {
        let xml = r#"<config>
  <moduleName>Pattern Test</moduleName>
  <installSteps><installStep name="Options"><optionalFileGroups>
    <group name="Patches" type="SelectAny"><plugins>
      <plugin name="SE Patch">
        <typeDescriptor><dependencyType>
          <defaultType name="Optional"/>
          <patterns><pattern>
            <dependencies><fileDependency file="Data/Skyrim.esm" state="Active"/></dependencies>
            <type name="Recommended"/>
          </pattern></patterns>
        </dependencyType></typeDescriptor>
        <files><file source="se.esp" destination=""/></files>
      </plugin>
      <plugin name="Missing Patch">
        <typeDescriptor><dependencyType>
          <defaultType name="Optional"/>
          <patterns><pattern>
            <dependencies><fileDependency file="Data/NotInstalled.esp" state="Active"/></dependencies>
            <type name="Recommended"/>
          </pattern></patterns>
        </dependencyType></typeDescriptor>
        <files><file source="missing.esp" destination=""/></files>
      </plugin>
    </plugins></group>
  </optionalFileGroups></installStep></installSteps>
</config>"#;
        let cfg = parse_module_config(xml).unwrap();
        let plugins = &cfg.install_steps[0].groups[0].plugins;
        let empty = std::collections::BTreeSet::new();
        assert_eq!(plugins[0].type_descriptor.patterns.len(), 1);
        assert_eq!(
            resolve_plugin_type(&plugins[0].type_descriptor, &BTreeMap::new(), &empty),
            PluginType::Optional
        );
        let mut files = std::collections::BTreeSet::new();
        files.insert("data/skyrim.esm".to_owned());
        assert_eq!(
            resolve_plugin_type(&plugins[0].type_descriptor, &BTreeMap::new(), &files),
            PluginType::Recommended
        );
        // 仅满足条件（游戏本体主文件存在）的补丁默认勾选，依赖缺失的选项不勾选。
        let sel = select_default(&cfg, &files);
        assert!(sel.selected[0][0][0]);
        assert!(!sel.selected[0][0][1]);
        assert!(sel.files.iter().any(|f| f.source == "se.esp"));
        assert!(!sel.files.iter().any(|f| f.source == "missing.esp"));
    }

    #[test]
    fn parse_real_fomod_config_root_optional_groups_and_file_dependency() {
        // 真实 FOMOD（ModConfig 5.0）使用 `<config>` 根元素、`optionalFileGroups` 容器与
        // `fileDependency file="..."` 属性；旧解析器只认 `<ModuleConfig>` / `<groups>` 会直接失败。
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<config xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:noNamespaceSchemaLocation="http://qconsulting.ca/fo3/ModConfig5.0.xsd">
  <moduleName>Open Shaders v2.29.0</moduleName>
  <moduleImage path="fomod/images/open-shaders-logo.png"/>
  <requiredInstallFiles>
    <folder source="Core" destination="."/>
  </requiredInstallFiles>
  <installSteps order="Explicit">
    <installStep name="Plugin Build">
      <optionalFileGroups order="Explicit">
        <group name="Plugin Build" type="SelectExactlyOne">
          <plugins order="Explicit">
            <plugin name="Default build (recommended)">
              <description>Default build</description>
              <files><folder source="DefaultBuild/SKSE" destination="SKSE"/></files>
              <typeDescriptor><type name="Recommended"/></typeDescriptor>
            </plugin>
            <plugin name="clang-cl build">
              <files><folder source="ClangCL/SKSE" destination="SKSE"/></files>
              <typeDescriptor>
                <dependencyType>
                  <defaultType name="Optional"/>
                  <patterns>
                    <pattern>
                      <dependencies operator="And"><fileDependency file="Data/Skyrim.esm" state="Active"/></dependencies>
                      <type name="Recommended"/>
                    </pattern>
                  </patterns>
                </dependencyType>
              </typeDescriptor>
            </plugin>
          </plugins>
        </group>
      </optionalFileGroups>
    </installStep>
  </installSteps>
</config>"#;
        let cfg = parse_module_config(xml).unwrap();
        assert_eq!(cfg.module_name, "Open Shaders v2.29.0");
        assert_eq!(cfg.required_install_files.len(), 1);
        assert!(cfg.required_install_files[0].is_folder);
        assert_eq!(cfg.required_install_files[0].destination, ".");
        cfg.validate().unwrap();
        assert_eq!(cfg.install_steps.len(), 1);
        assert_eq!(cfg.install_steps[0].groups.len(), 1);
        let group = &cfg.install_steps[0].groups[0];
        assert_eq!(group.group_type, GroupType::SelectExactlyOne);
        assert_eq!(group.plugins.len(), 2);
        assert_eq!(group.plugins[0].type_descriptor.kind, PluginType::Recommended);
        assert_eq!(group.plugins[1].type_descriptor.kind, PluginType::Optional);
        let sel = select_default(&cfg, &Default::default());
        assert_eq!(sel.selected_names, vec![vec!["Default build (recommended)".to_owned()]]);
        assert_eq!(sel.files.len(), 2);
    }

    #[test]
    fn hidden_steps_keep_matrix_alignment_and_file_flags_are_honored() {
        let xml = r#"<config>
  <moduleName>Flags Test</moduleName>
  <installSteps>
    <installStep name="Hidden Step">
      <visible><dependencies><fileDependency file="Data/NotInstalled.esp" state="Active"/></dependencies></visible>
      <optionalFileGroups><group name="Hidden Group" type="SelectExactlyOne"><plugins>
        <plugin name="Hidden Option">
          <typeDescriptor><type name="Required"/></typeDescriptor>
          <files><file source="hidden.esp" destination=""/></files>
        </plugin>
      </plugins></group></optionalFileGroups>
    </installStep>
    <installStep name="Visible Step">
      <optionalFileGroups><group name="Core" type="SelectExactlyOne"><plugins>
        <plugin name="Selected A">
          <typeDescriptor><type name="Recommended"/></typeDescriptor>
          <files><file source="selected.esp" destination=""/></files>
        </plugin>
        <plugin name="Unselected B">
          <typeDescriptor><type name="Optional"/></typeDescriptor>
          <files>
            <file source="normal.esp" destination=""/>
            <file source="always.esp" destination="" alwaysInstall="true"/>
            <file source="usable.esp" destination="" installIfUsable="true"/>
            <file source="selected.esp" destination=""/>
          </files>
        </plugin>
        <plugin name="Unusable C">
          <typeDescriptor><type name="NotUsable"/></typeDescriptor>
          <files><file source="never.esp" destination="" installIfUsable="true"/></files>
        </plugin>
      </plugins></group></optionalFileGroups>
    </installStep>
  </installSteps>
</config>"#;
        let cfg = parse_module_config(xml).unwrap();
        cfg.validate().unwrap();
        let empty = std::collections::BTreeSet::new();
        let sel = select_default(&cfg, &empty);
        assert_eq!(sel.selected.len(), 2, "隐藏步骤也必须保留占位矩阵");
        assert_eq!(sel.selected[0].len(), 1);
        assert!(!sel.selected[0][0][0]);
        assert!(sel.selected_names[0].is_empty());
        assert_eq!(sel.selected_names[1], vec!["Selected A".to_owned()]);
        let sources: Vec<&str> = sel.files.iter().map(|f| f.source.as_str()).collect();
        assert!(sources.contains(&"selected.esp"));
        assert!(sources.contains(&"always.esp"));
        assert!(sources.contains(&"usable.esp"));
        assert!(!sources.contains(&"hidden.esp"));
        assert!(!sources.contains(&"normal.esp"));
        assert!(!sources.contains(&"never.esp"));
        // 源路径与目标路径完全相同的条目只保留一份。
        assert_eq!(
            sources.iter().filter(|s| **s == "selected.esp").count(),
            1
        );
        let again = selection_from_matrix(&cfg, &empty, &sel.selected);
        assert_eq!(again.files, sel.files);
        assert_eq!(again.selected, sel.selected);
    }

    #[test]
    fn module_dependencies_gate_installation_against_visible_files() {
        let mut cfg = ModuleConfig::new("Dep Gate");
        cfg.module_dependencies = Some(Dependency::file("Data/Skyrim.esm", FileState::Active));
        let empty = std::collections::BTreeSet::new();
        assert!(!module_dependencies_hold(&cfg, &empty));
        let mut files = std::collections::BTreeSet::new();
        files.insert("data/skyrim.esm".to_owned());
        assert!(module_dependencies_hold(&cfg, &files));
        cfg.module_dependencies = None;
        assert!(module_dependencies_hold(&cfg, &empty));
    }

    #[test]
    fn zip_unicode_path_extra_field_decodes_names_without_utf8_flag() {
        let raw = b"\xd6\xd0\xce\xc4.esp"; // GBK 编码的“中文.esp”，无 UTF-8 标志
        let utf8 = "中文.esp".as_bytes();
        let mut extra = Vec::new();
        extra.extend_from_slice(&0x7075u16.to_le_bytes());
        extra.extend_from_slice(&((5 + utf8.len()) as u16).to_le_bytes());
        extra.push(1);
        extra.extend_from_slice(&crc32_ieee(raw).to_le_bytes());
        extra.extend_from_slice(utf8);
        assert_eq!(
            unicode_path_extra_field(&extra, raw).as_deref(),
            Some("中文.esp")
        );
        // 摘要不匹配时拒绝采用扩展字段。
        assert_eq!(unicode_path_extra_field(&extra, b"other.esp"), None);

        // 构造单条中央目录记录验证解析入口。
        let mut cd = Vec::new();
        cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes()); // flags：未设置 UTF-8
        cd.extend_from_slice(&0u16.to_le_bytes()); // method stored
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        cd.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(raw);
        cd.extend_from_slice(&extra);
        let entries = parse_zip_central_directory(&cd, 1).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "中文.esp");
    }

    #[test]
    fn malformed_xml_is_rejected() {
        assert!(parse_module_config("<ModuleConfig><moduleName>x</ModuleConfig>").is_err());
        assert!(parse_module_config("<Other/>").is_err());
    }

    #[test]
    fn archive_entry_helpers_normalize_paths_and_match_patterns() {
        let dest = Path::new("dest");
        assert_eq!(normalize_archive_entry_name("Data\\Sub/"), "Data/Sub");
        assert_eq!(
            archive_entry_dest_path(dest, "Data\\Meshes/a.nif").unwrap(),
            dest.join("Data").join("Meshes").join("a.nif")
        );
        assert!(archive_entry_dest_path(dest, "../escape").is_err());
        assert!(archive_entry_dest_path(dest, "C:/abs").is_err());
        assert!(archive_entry_matches_patterns("Data/foo.esp", &[]));
        assert!(archive_entry_matches_patterns("Data/foo.esp", &["data".into()]));
        assert!(archive_entry_matches_patterns("Data", &["/DATA/".into()]));
        assert!(!archive_entry_matches_patterns("Data2/foo.esp", &["data".into()]));
    }
}