//! 纯 Rust 的 TES4/SSE BSA（v105）读取、解包与打包实现。
//!
//! 参考公开的 Bethesda BSA 格式说明与开源实现（dream_archive / libbsarch）：
//! - v105 目录记录 24 字节，文件记录 16 字节；
//! - 512 字节哈希由文件名四段 + SDBM 风格 CRC（乘数 0x1003F）组成；
//! - 压缩档案使用 LZ4 帧（解压时同时兼容裸 LZ4 块）；本模块打包默认不压缩（合法 BSA）。
//!
//! 解包只接受安全的相对路径，拒绝 `..`、盘符、绝对路径与 NUL。

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

const HEADER_SIZE: usize = 36;
const FLAG_DIRECTORY_STRINGS: u32 = 0x1;
const FLAG_FILE_STRINGS: u32 = 0x2;
const FLAG_COMPRESSED: u32 = 0x4;
const FLAG_EMBEDDED_FILE_NAMES: u32 = 0x100;
const SIZE_FLAG_COMPRESSION_TOGGLED: u32 = 1 << 30;
const SIZE_MASK: u32 = !((1 << 30) | (1 << 31));
const OFFSET_MASK: u32 = !(1 << 31);

/// 归档中的一个文件条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BsaEntry {
    /// 归档内路径（反斜杠分隔，去掉前导斜杠）。
    pub path: String,
    /// 原始文件大小（未压缩）。
    pub size: u32,
    /// 归档内数据偏移。
    pub offset: u32,
    /// 记录中的存储大小（含压缩头与可选内嵌文件名）。
    pub stored_size: u32,
    pub compressed: bool,
}

/// 打开的 BSA 归档（v105 压缩 / 非压缩，v103/104 非压缩）。
pub struct BsaArchive {
    file: File,
    version: u32,
    flags: u32,
    entries: Vec<BsaEntry>,
}

/// 打包结果摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BsaPackSummary {
    pub file_count: usize,
    pub folder_count: usize,
    pub bytes_written: u64,
    pub archive_types: u32,
}

impl BsaArchive {
    /// 打开并解析 BSA 目录（只读，不读取文件内容）。
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|e| format!("打开 BSA 失败：{e}"))?;
        let file_len = file
            .metadata()
            .map_err(|e| format!("读取 BSA 大小失败：{e}"))?
            .len();
        if file_len < HEADER_SIZE as u64 {
            return Err("不是有效的 BSA：文件过短".into());
        }
        let mut header = [0u8; HEADER_SIZE];
        file.read_exact(&mut header)
            .map_err(|e| format!("读取 BSA 头失败：{e}"))?;
        if &header[0..4] != b"BSA\0" {
            return Err("不是有效的 BSA：缺少 BSA\\0 标记".into());
        }
        let version = le_u32(&header, 4);
        if !(103..=105).contains(&version) {
            return Err(format!("不支持的 BSA 版本：{version}"));
        }
        let folder_offset = le_u32(&header, 8) as u64;
        if folder_offset != HEADER_SIZE as u64 {
            return Err("BSA 头偏移异常".into());
        }
        let flags = le_u32(&header, 12);
        if flags & 0x40 != 0 {
            return Err("不支持 Xbox 360 版 BSA".into());
        }
        if version >= 104 && flags & 0x4 != 0 && flags & 0x200 != 0 {
            return Err("不支持 XMem 压缩的 BSA".into());
        }
        let folder_count = le_u32(&header, 16) as usize;
        let file_count = le_u32(&header, 20) as usize;
        let _folder_names_len = le_u32(&header, 24) as usize;
        let file_names_len = le_u32(&header, 28) as usize;
        if folder_count > 1_000_000 || file_count > 10_000_000 {
            return Err("BSA 目录数量异常".into());
        }

        // 读取目录记录。
        file.seek(SeekFrom::Start(folder_offset))
            .map_err(|e| format!("定位 BSA 目录失败：{e}"))?;
        let record_size = if version == 105 { 24 } else { 16 };
        let mut dir_records = Vec::with_capacity(folder_count);
        let mut rec_buf = vec![0u8; record_size];
        for _ in 0..folder_count {
            file.read_exact(&mut rec_buf)
                .map_err(|_| "BSA 目录记录不完整".to_string())?;
            let count = le_u32(&rec_buf, 8);
            dir_records.push(count);
        }

        // 顺序读取文件夹块（bzstring 文件夹名 + 文件记录）。
        let mut entries = Vec::with_capacity(file_count);
        let mut file_names_in_order: Vec<String> = Vec::new();
        for count in dir_records {
            let folder_name = if flags & FLAG_DIRECTORY_STRINGS != 0 {
                let len = read_u8(&mut file)? as usize;
                if len == 0 {
                    return Err("BSA 文件夹名为空".into());
                }
                let mut raw = vec![0u8; len];
                file.read_exact(&mut raw)
                    .map_err(|_| "BSA 文件夹名不完整".to_string())?;
                if raw.last() != Some(&0) {
                    return Err("BSA 文件夹名缺少结束符".into());
                }
                let name = String::from_utf8_lossy(&raw[..len - 1]).into_owned();
                normalize_folder_name(&name)
            } else {
                String::new()
            };
            let mut all_file_info = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let mut rec = [0u8; 16];
                file.read_exact(&mut rec)
                    .map_err(|_| "BSA 文件记录不完整".to_string())?;
                let raw_size = le_u32(&rec, 8);
                let raw_offset = le_u32(&rec, 12);
                let stored_size = raw_size & SIZE_MASK;
                let offset = raw_offset & OFFSET_MASK;
                let toggled = raw_size & SIZE_FLAG_COMPRESSION_TOGGLED != 0;
                let compressed = (flags & FLAG_COMPRESSED != 0) ^ toggled;
                all_file_info.push((stored_size, offset, compressed));
            }
            // 暂时不知道文件名，先占位保存 folder。
            for (stored_size, offset, compressed) in all_file_info {
                entries.push((
                    folder_name.clone(),
                    BsaEntry {
                        path: String::new(),
                        size: 0,
                        offset,
                        stored_size,
                        compressed,
                    },
                ));
            }
        }
        if entries.len() != file_count {
            return Err(format!(
                "BSA 文件数与目录不一致：期望 {file_count}，实际 {}",
                entries.len()
            ));
        }

        // 读取文件名表（zstring 列表），与文件记录顺序一一对应。
        if flags & FLAG_FILE_STRINGS != 0 {
            let mut names_buf = vec![0u8; file_names_len];
            file.read_exact(&mut names_buf)
                .map_err(|_| "BSA 文件名表不完整".to_string())?;
            file_names_in_order = parse_zstrings(&names_buf, file_count)?;
        }
        let embedded = flags & FLAG_EMBEDDED_FILE_NAMES != 0;
        let mut final_entries = Vec::with_capacity(file_count);
        for (idx, (folder, mut entry)) in entries.into_iter().enumerate() {
            let mut name = file_names_in_order.get(idx).cloned().unwrap_or_default();
            if embedded && name.is_empty() {
                // 从数据区头部读取内嵌文件名（bstring）。
                file.seek(SeekFrom::Start(entry.offset as u64))
                    .map_err(|e| format!("定位 BSA 内嵌文件名失败：{e}"))?;
                if entry.stored_size == 0 {
                    return Err("BSA 条目缺少内嵌文件名".into());
                }
                let len = read_u8(&mut file)? as usize;
                let mut raw = vec![0u8; len];
                file.read_exact(&mut raw)
                    .map_err(|_| "BSA 内嵌文件名不完整".to_string())?;
                let full = String::from_utf8_lossy(&raw).into_owned();
                if let Some(pos) = full.rfind(['/', '\\']) {
                    name = full[pos + 1..].to_owned();
                } else {
                    name = full;
                }
            }
            if name.is_empty() {
                return Err("BSA 缺少文件名（无文件名表也未内嵌文件名）".into());
            }
            let path = if folder.is_empty() {
                name
            } else {
                format!("{folder}\\{name}")
            };
            entry.path = path.replace('/', "\\");
            final_entries.push(entry);
        }
        for entry in &mut final_entries {
            entry.size = Self::original_size(&mut file, entry, flags)?;
        }
        Ok(Self {
            file,
            version,
            flags,
            entries: final_entries,
        })
    }

    pub fn version(&self) -> u32 {
        self.version
    }
    pub fn entries(&self) -> &[BsaEntry] {
        &self.entries
    }

    fn original_size(file: &mut File, entry: &BsaEntry, flags: u32) -> Result<u32, String> {
        if !entry.compressed {
            let mut size = entry.stored_size;
            if flags & FLAG_EMBEDDED_FILE_NAMES != 0 {
                file.seek(SeekFrom::Start(entry.offset as u64))
                    .map_err(|e| format!("定位 BSA 条目失败：{e}"))?;
                let len = read_u8(file)? as usize;
                size = size.saturating_sub((1 + len) as u32);
            }
            return Ok(size);
        }
        file.seek(SeekFrom::Start(entry.offset as u64))
            .map_err(|e| format!("定位 BSA 压缩条目失败：{e}"))?;
        if flags & FLAG_EMBEDDED_FILE_NAMES != 0 {
            let len = read_u8(file)? as usize;
            file.seek(SeekFrom::Start((entry.offset as u64) + (1 + len) as u64))
                .map_err(|e| format!("定位 BSA 压缩数据失败：{e}"))?;
        }
        let mut buf = [0u8; 4];
        file.read_exact(&mut buf)
            .map_err(|_| "BSA 压缩条目缺少解压长度".to_string())?;
        Ok(le_u32(&buf, 0))
    }

    /// 读取单个条目的解压后字节。
    pub fn read_entry(&mut self, entry: &BsaEntry) -> Result<Vec<u8>, String> {
        let mut payload = vec![0u8; entry.stored_size as usize];
        self.file
            .seek(SeekFrom::Start(entry.offset as u64))
            .map_err(|e| format!("定位 BSA 数据失败：{e}"))?;
        self.file
            .read_exact(&mut payload)
            .map_err(|_| "BSA 数据不完整".to_string())?;
        let mut start = 0usize;
        if self.flags & FLAG_EMBEDDED_FILE_NAMES != 0 {
            let Some(&len) = payload.first() else {
                return Err("BSA 条目为空".into());
            };
            start = 1 + len as usize;
            if start > payload.len() {
                return Err("BSA 内嵌文件名越界".into());
            }
        }
        let body = &payload[start..];
        if !entry.compressed {
            return Ok(body.to_vec());
        }
        if body.len() < 4 {
            return Err("BSA 压缩条目过短".into());
        }
        let expected = le_u32(body, 0) as usize;
        let compressed = &body[4..];
        if expected > 512 * 1024 * 1024 {
            return Err("BSA 条目解压后过大".into());
        }
        if (self.flags & FLAG_COMPRESSED != 0) && self.version == 105 {
            let out = lz4_decompress(compressed, expected)?;
            if out.len() != expected {
                return Err(format!(
                    "BSA 解压长度不符：期望 {expected}，实际 {}",
                    out.len()
                ));
            }
            Ok(out)
        } else {
            Err(format!(
                "暂不支持 v{} 的压缩 BSA（仅支持 Skyrim SE v105 的 LZ4）",
                self.version
            ))
        }
    }

    /// 解压全部文件到 `dest` 目录（保留相对目录结构）。
    pub fn extract_all<F: FnMut(usize, usize)>(
        &mut self,
        dest: &Path,
        mut on_progress: F,
    ) -> Result<usize, String> {
        fs::create_dir_all(dest).map_err(|e| format!("创建解压目录失败：{e}"))?;
        let total = self.entries.len();
        let entries = self.entries.clone();
        for (idx, entry) in entries.iter().enumerate() {
            let safe = safe_relative_path(&entry.path)
                .ok_or_else(|| format!("BSA 内含不安全路径：{}", entry.path))?;
            let mut out_path = PathBuf::from(dest);
            out_path.push(safe);
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("创建解压子目录失败：{e}"))?;
            }
            let bytes = self.read_entry(entry)?;
            fs::write(&out_path, bytes).map_err(|e| format!("写入解压文件失败：{e}"))?;
            on_progress(idx + 1, total);
        }
        Ok(total)
    }
}

/// 将目录打包为 Skyrim SE 可读的 BSA v105（未压缩）到 `out`。
///
/// 跳过顶层 `meta.ini` 与 `.bsa`/`.ba2` 文件；不跟随符号链接；空目录不报错。
pub fn pack_directory(src: &Path, out: &Path) -> Result<BsaPackSummary, String> {
    if !src.is_dir() {
        return Err("要压缩的路径不是文件夹".into());
    }
    let mut files = Vec::new();
    collect_files(src, src, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.is_empty() {
        return Err("文件夹内没有可打包的文件".into());
    }

    // 按文件夹分组。
    struct SrcFile {
        rel: String,
        name: String,
        full: PathBuf,
        size: u32,
        file_hash: u64,
    }
    let mut folder_map: BTreeMap<String, Vec<SrcFile>> = BTreeMap::new();
    let mut archive_types = 0u32;
    for (rel, full) in &files {
        let size = fs::metadata(full)
            .map_err(|e| format!("读取文件信息失败：{e}"))?
            .len();
        if size > u32::MAX as u64 {
            return Err(format!("文件过大，无法写入 BSA：{rel}"));
        }
        let (folder, name) = split_folder_name(rel);
        archive_types |= archive_type_for(&folder, &name);
        let file_hash = hash_file(name.as_bytes()).0.numeric();
        folder_map.entry(folder.clone()).or_default().push(SrcFile {
            rel: rel.clone(),
            name,
            full: full.clone(),
            size: size as u32,
            file_hash,
        });
    }
    if archive_types == 0 {
        archive_types = 0x100;
    }
    // 同文件夹内按哈希与名称排序（Bethesda 工具习惯）。
    for list in folder_map.values_mut() {
        list.sort_by(|a, b| a.file_hash.cmp(&b.file_hash).then_with(|| a.name.cmp(&b.name)));
    }
    let folders: Vec<(String, Vec<SrcFile>)> = folder_map.into_iter().collect();
    let folder_count = folders.len();
    let file_count: usize = folders.iter().map(|(_, f)| f.len()).sum();

    // 计算布局。
    let records_bytes = folder_count * 24;
    let block_offset = HEADER_SIZE + records_bytes;
    let mut folder_block_offsets = Vec::with_capacity(folder_count);
    let mut block_bytes = 0usize;
    let mut folder_names_len = 0usize;
    let mut file_names_len = 0usize;
    for (folder, list) in &folders {
        folder_block_offsets.push(block_offset + block_bytes);
        let display = if folder.is_empty() { "." } else { folder.as_str() };
        folder_names_len += display.len() + 1;
        file_names_len += list.iter().map(|f| f.name.len() + 1).sum::<usize>();
        block_bytes += 1 + display.len() + 1 + list.len() * 16;
    }
    let data_start = block_offset + block_bytes + file_names_len;
    // 计算每个文件的数据偏移（4 字节对齐）。
    let mut cursor_offset = align4(data_start);
    let mut file_offsets: Vec<Vec<(u32, u32)>> = Vec::with_capacity(folder_count);
    for (_, list) in &folders {
        let mut offs = Vec::with_capacity(list.len());
        for f in list {
            offs.push((cursor_offset as u32, f.size));
            cursor_offset = align4(cursor_offset + f.size as usize);
        }
        file_offsets.push(offs);
    }
    let total_size = cursor_offset as u64;

    let parent = out.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| format!("创建 BSA 输出目录失败：{e}"))?;
    let tmp_path = out.with_extension("bsa.tmp-mossc");
    let mut file = File::create(&tmp_path).map_err(|e| format!("创建 BSA 文件失败：{e}"))?;

    // 头部。
    file.write_all(b"BSA\0").map_err(io_err)?;
    write_u32(&mut file, 105)?;
    write_u32(&mut file, HEADER_SIZE as u32)?;
    write_u32(
        &mut file,
        FLAG_DIRECTORY_STRINGS | FLAG_FILE_STRINGS,
    )?;
    write_u32(&mut file, folder_count as u32)?;
    write_u32(&mut file, file_count as u32)?;
    write_u32(&mut file, folder_names_len as u32)?;
    write_u32(&mut file, file_names_len as u32)?;
    file.write_all(&(archive_types as u16).to_le_bytes())
        .map_err(io_err)?;
    file.write_all(&0u16.to_le_bytes()).map_err(io_err)?; // padding

    // 文件夹记录（v105: hash 8 + count 4 + unknown 4 + offset 8）。
    for (idx, (folder, list)) in folders.iter().enumerate() {
        let display = if folder.is_empty() { "." } else { folder.as_str() };
        let (hash, _) = hash_directory(display.as_bytes());
        file.write_all(&hash.numeric().to_le_bytes()).map_err(io_err)?;
        write_u32(&mut file, list.len() as u32)?;
        write_u32(&mut file, 0)?;
        file.write_all(&(folder_block_offsets[idx] as u64).to_le_bytes())
            .map_err(io_err)?;
    }

    // 文件夹块：bzstring + 文件记录。
    for (idx, (folder, list)) in folders.iter().enumerate() {
        let display = if folder.is_empty() { "." } else { folder.as_str() };
        file.write_all(&[(display.len() + 1) as u8]).map_err(io_err)?;
        file.write_all(display.as_bytes()).map_err(io_err)?;
        file.write_all(&[0u8]).map_err(io_err)?;
        for (fidx, f) in list.iter().enumerate() {
            let (offset, size) = file_offsets[idx][fidx];
            file.write_all(&f.file_hash.to_le_bytes()).map_err(io_err)?;
            write_u32(&mut file, size)?;
            write_u32(&mut file, offset)?;
        }
    }

    // 文件名表。
    for (_, list) in &folders {
        for f in list {
            file.write_all(f.name.as_bytes()).map_err(io_err)?;
            file.write_all(&[0u8]).map_err(io_err)?;
        }
    }

    // 数据区（对齐）。
    let mut written = file.stream_position().map_err(io_err)?;
    for (idx, (_, list)) in folders.iter().enumerate() {
        for (fidx, f) in list.iter().enumerate() {
            let (offset, _) = file_offsets[idx][fidx];
            if written < offset as u64 {
                file.write_all(&vec![0u8; (offset as u64 - written) as usize])
                    .map_err(io_err)?;
                written = offset as u64;
            }
            let mut src = File::open(&f.full).map_err(|e| format!("打开源文件失败：{e}"))?;
            let copied = io::copy(&mut src, &mut file).map_err(io_err)?;
            if copied != f.size as u64 {
                return Err(format!("源文件大小在打包期间发生变化：{}", f.rel));
            }
            written += copied;
        }
    }
    file.flush().map_err(io_err)?;
    drop(file);
    let actual = fs::metadata(&tmp_path).map_err(io_err)?.len();
    let _ = total_size;
    if out.exists() {
        fs::remove_file(out).map_err(|e| format!("替换旧 BSA 失败：{e}"))?;
    }
    fs::rename(&tmp_path, out).map_err(|e| format!("写入 BSA 失败：{e}"))?;
    Ok(BsaPackSummary {
        file_count,
        folder_count,
        bytes_written: actual,
        archive_types,
    })
}


fn collect_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let iter = fs::read_dir(dir).map_err(|e| format!("读取目录失败：{e}"))?;
    for item in iter {
        let item = item.map_err(io_err)?;
        let file_type = item.file_type().map_err(io_err)?;
        if file_type.is_symlink() {
            continue;
        }
        let path = item.path();
        if file_type.is_dir() {
            collect_files(root, &path, out)?;
        } else if file_type.is_file() {
            let rel_path = path
                .strip_prefix(root)
                .map_err(|_| "路径不在源目录内".to_string())?;
            let rel = rel_path
                .components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\\");
            if rel.is_empty() {
                continue;
            }
            let lower = rel.to_ascii_lowercase();
            if lower == "meta.ini" || lower.ends_with(".bsa") || lower.ends_with(".ba2") {
                continue;
            }
            out.push((rel, path));
        }
    }
    Ok(())
}

fn split_folder_name(rel: &str) -> (String, String) {
    let normalized = rel.replace('/', "\\");
    match normalized.rfind('\\') {
        Some(pos) => (
            normalized[..pos].to_ascii_lowercase(),
            normalized[pos + 1..].to_owned(),
        ),
        None => (String::new(), normalized),
    }
}

fn archive_type_for(folder: &str, name: &str) -> u32 {
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let folder = folder.to_ascii_lowercase();
    let mut flags = 0u32;
    match ext.as_str() {
        "nif" => flags |= 0x1,
        "dds" | "tga" | "png" | "jpg" | "jpeg" | "bmp" => flags |= 0x2,
        "swf" => flags |= 0x4,
        "wav" | "xwm" | "fuz" | "lip" => flags |= 0x8,
        "fnt" | "tex" => flags |= 0x80,
        "vso" | "frag" | "vert" => flags |= 0x20,
        "spt" => flags |= 0x40,
        _ => {}
    }
    if folder.contains("voice") && flags & 0x8 != 0 {
        flags |= 0x10;
    }
    if flags == 0 {
        flags = 0x100;
    }
    flags
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn normalize_folder_name(name: &str) -> String {
    let n = name.trim_matches(['/', '\\']);
    if n == "." {
        String::new()
    } else {
        n.replace('/', "\\")
    }
}

fn parse_zstrings(buf: &[u8], expected: usize) -> Result<Vec<String>, String> {
    let mut out = Vec::with_capacity(expected);
    let mut start = 0usize;
    for (idx, &b) in buf.iter().enumerate() {
        if b == 0 {
            out.push(String::from_utf8_lossy(&buf[start..idx]).into_owned());
            start = idx + 1;
            if out.len() == expected {
                break;
            }
        }
    }
    if out.len() != expected {
        return Err("BSA 文件名表条目数不足".into());
    }
    Ok(out)
}

/// 检查并转换为安全的相对路径。
fn safe_relative_path(name: &str) -> Option<PathBuf> {
    if name.contains('\0') {
        return None;
    }
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return None;
    }
    let mut out = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

// ===== 哈希（与 dream_archive / BSA 格式一致） =====

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct HashFields {
    last: u8,
    last2: u8,
    length: u8,
    first: u8,
    crc: u32,
}

impl HashFields {
    fn numeric(self) -> u64 {
        (self.last as u64)
            | ((self.last2 as u64) << 8)
            | ((self.length as u64) << 16)
            | ((self.first as u64) << 24)
            | ((self.crc as u64) << 32)
    }
}

fn crc32_bsa(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in bytes {
        crc = (b as u32).wrapping_add(crc.wrapping_mul(0x1003f));
    }
    crc
}

fn normalize_hash_path(path: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = path
        .iter()
        .map(|&b| match b {
            b'/' => b'\\',
            b'A'..=b'Z' => b + 32,
            _ => b,
        })
        .collect();
    while out.last() == Some(&b'\\') {
        out.pop();
    }
    while out.first() == Some(&b'\\') {
        out.remove(0);
    }
    if out.is_empty() || out.len() >= 260 {
        out.clear();
        out.push(b'.');
    }
    out
}

fn hash_normalized_directory(path: &[u8]) -> HashFields {
    let mut hash = HashFields::default();
    let len = path.len();
    if len >= 3 {
        hash.last2 = path[len - 2];
    }
    if len >= 1 {
        hash.last = path[len - 1];
        hash.first = path[0];
    }
    hash.length = len as u8;
    if hash.length > 3 {
        hash.crc = crc32_bsa(&path[1..len - 2]);
    }
    hash
}

fn hash_directory(path: &[u8]) -> (HashFields, Vec<u8>) {
    let normalized = normalize_hash_path(path);
    let h = hash_normalized_directory(&normalized);
    (h, normalized)
}

fn hash_file(path: &[u8]) -> (HashFields, Vec<u8>) {
    let mut normalized = normalize_hash_path(path);
    if let Some(pos) = normalized.iter().rposition(|b| *b == b'\\') {
        normalized.drain(..=pos);
    }
    (hash_normalized_file(&normalized), normalized)
}

fn hash_normalized_file(path: &[u8]) -> HashFields {
    const LUT: [u32; 6] = [
        make_four(b""),
        make_four(b".nif"),
        make_four(b".kf"),
        make_four(b".dds"),
        make_four(b".wav"),
        make_four(b".adp"),
    ];
    let (stem, extension) = if let Some(split_at) = path.iter().rposition(|b| *b == b'.') {
        (&path[..split_at], &path[split_at..])
    } else {
        (path, &[][..])
    };
    if stem.is_empty() || stem.len() >= 260 || extension.len() >= 16 {
        return HashFields::default();
    }
    let mut hash = hash_normalized_directory(stem);
    hash.crc = hash.crc.wrapping_add(crc32_bsa(extension));
    let fourcc = make_four(extension);
    if let Some(index) = LUT.iter().position(|v| *v == fourcc) {
        let index = index as u8;
        hash.first = hash.first.wrapping_add(32u8.wrapping_mul(index & 0xfc));
        hash.last = hash.last.wrapping_add((index & 0xfe).wrapping_shl(6));
        hash.last2 = hash.last2.wrapping_add(index.wrapping_shl(7));
    }
    hash
}

const fn make_four(bytes: &[u8]) -> u32 {
    let mut v = 0u32;
    let mut i = 0;
    while i < 4 {
        let b = if i < bytes.len() { bytes[i] } else { 0 };
        v |= (b as u32) << (i * 8);
        i += 1;
    }
    v
}

// ===== LZ4 解压 =====

fn lz4_decompress(input: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    if input.len() >= 4 && input[..4] == [0x04, 0x22, 0x4D, 0x18] {
        lz4_frame_decompress(input, expected)
    } else {
        let mut out = Vec::with_capacity(expected);
        lz4_block_decompress(input, &mut out, expected)?;
        Ok(out)
    }
}

fn lz4_frame_decompress(input: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let mut pos = 4usize;
    if input.len() < pos + 3 {
        return Err("LZ4 帧头不完整".into());
    }
    let flg = input[pos];
    pos += 1;
    let _bd = input[pos];
    pos += 1;
    let content_size = flg & 0x08 != 0;
    let _content_checksum = flg & 0x04 != 0;
    let dict_id = flg & 0x01 != 0;
    let block_checksum = flg & 0x10 != 0;
    if content_size {
        if input.len() < pos + 8 {
            return Err("LZ4 内容长度缺失".into());
        }
        pos += 8;
    }
    if dict_id {
        if input.len() < pos + 4 {
            return Err("LZ4 字典 ID 缺失".into());
        }
        pos += 4;
    }
    if input.len() < pos + 1 {
        return Err("LZ4 头校验缺失".into());
    }
    pos += 1; // header checksum
    let mut out: Vec<u8> = Vec::with_capacity(expected);
    loop {
        if input.len() < pos + 4 {
            return Err("LZ4 块头不完整".into());
        }
        let raw = le_u32(input, pos);
        pos += 4;
        if raw == 0 {
            break;
        }
        let uncompressed_block = raw & 0x8000_0000 != 0;
        let size = (raw & 0x7fff_ffff) as usize;
        if input.len() < pos + size {
            return Err("LZ4 块数据不完整".into());
        }
        let block = &input[pos..pos + size];
        pos += size;
        if uncompressed_block {
            out.extend_from_slice(block);
        } else {
            lz4_block_decompress(block, &mut out, expected)?;
        }
        if block_checksum {
            if input.len() < pos + 4 {
                return Err("LZ4 块校验不完整".into());
            }
            pos += 4;
        }
        if out.len() > 512 * 1024 * 1024 {
            return Err("LZ4 输出过大".into());
        }
    }
    Ok(out)
}

fn lz4_block_decompress(input: &[u8], out: &mut Vec<u8>, expected: usize) -> Result<(), String> {
    let mut pos = 0usize;
    while pos < input.len() {
        let token = input[pos];
        pos += 1;
        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if pos >= input.len() {
                    return Err("LZ4 字面量长度不完整".into());
                }
                let b = input[pos];
                pos += 1;
                lit_len = lit_len
                    .checked_add(b as usize)
                    .ok_or_else(|| "LZ4 长度溢出".to_string())?;
                if b != 255 {
                    break;
                }
            }
        }
        if pos + lit_len > input.len() {
            return Err("LZ4 字面量越界".into());
        }
        out.extend_from_slice(&input[pos..pos + lit_len]);
        pos += lit_len;
        if pos >= input.len() {
            break;
        }
        if pos + 2 > input.len() {
            return Err("LZ4 偏移不完整".into());
        }
        let offset = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
        pos += 2;
        if offset == 0 || offset > out.len() {
            return Err("LZ4 回溯偏移非法".into());
        }
        let mut match_len = (token & 0x0f) as usize + 4;
        if (token & 0x0f) == 15 {
            loop {
                if pos >= input.len() {
                    return Err("LZ4 匹配长度不完整".into());
                }
                let b = input[pos];
                pos += 1;
                match_len = match_len
                    .checked_add(b as usize)
                    .ok_or_else(|| "LZ4 匹配长度溢出".to_string())?;
                if b != 255 {
                    break;
                }
            }
        }
        if out.len() + match_len > 512 * 1024 * 1024 {
            return Err("LZ4 输出过大".into());
        }
        let start = out.len() - offset;
        for i in 0..match_len {
            let b = out[start + i];
            out.push(b);
        }
        if expected > 0 && out.len() > expected + 64 * 1024 {
            return Err("LZ4 解压超出预期长度".into());
        }
    }
    Ok(())
}

// ===== 小工具 =====

fn le_u32(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

fn read_u8(file: &mut File) -> Result<u8, String> {
    let mut b = [0u8; 1];
    file.read_exact(&mut b)
        .map_err(|_| "BSA 读取意外结束".to_string())?;
    Ok(b[0])
}

fn write_u32(w: &mut impl Write, v: u32) -> Result<(), String> {
    w.write_all(&v.to_le_bytes()).map_err(io_err)
}

fn io_err(e: io::Error) -> String {
    format!("BSA 读写失败：{e}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lz4_block_roundtrip_literals_and_matches() {
        // "abcd" 字面量 + 偏移 4 + 匹配 4 字节 = "abcdabcd"。
        let block = [0x40, b'a', b'b', b'c', b'd', 0x04, 0x00];
        let mut out = Vec::new();
        lz4_block_decompress(&block, &mut out, 8).unwrap();
        assert_eq!(out, b"abcdabcd");
    }

    #[test]
    fn hash_paths_are_deterministic_and_case_insensitive() {
        let (h1, n1) = hash_directory(b"Meshes/Actors");
        let (h2, n2) = hash_directory(b"meshes\\actors\\");
        assert_eq!(n1, n2);
        assert_eq!(h1.numeric(), h2.numeric());
        assert_eq!(n1, b"meshes\\actors");
        let (f1, _) = hash_file(b"folder/Sword.NIF");
        let (f2, _) = hash_file(b"sword.nif");
        assert_eq!(f1.numeric(), f2.numeric());
        assert_ne!(f1.numeric(), 0);
    }

    #[test]
    fn pack_and_extract_roundtrip() {
        let root = std::env::temp_dir().join(format!("mossc-bsa-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let src = root.join("src");
        fs::create_dir_all(src.join("meshes")).unwrap();
        fs::create_dir_all(src.join("textures")).unwrap();
        fs::write(src.join("meta.ini"), b"ignored").unwrap();
        fs::write(src.join("meshes").join("a.nif"), b"NIFDATA123").unwrap();
        fs::write(src.join("textures").join("b.dds"), b"DDSDATA").unwrap();
        fs::write(src.join("root.txt"), b"root").unwrap();
        let bsa = root.join("out.bsa");
        let summary = pack_directory(&src, &bsa).unwrap();
        assert_eq!(summary.file_count, 3);
        assert_eq!(summary.folder_count, 3);

        let mut archive = BsaArchive::open(&bsa).unwrap();
        assert_eq!(archive.entries().len(), 3);
        let dest = root.join("dest");
        let mut progress = 0usize;
        let n = archive
            .extract_all(&dest, |done, _| progress = done)
            .unwrap();
        assert_eq!(n, 3);
        assert_eq!(progress, 3);
        assert_eq!(fs::read(dest.join("meshes").join("a.nif")).unwrap(), b"NIFDATA123");
        assert_eq!(fs::read(dest.join("textures").join("b.dds")).unwrap(), b"DDSDATA");
        assert_eq!(fs::read(dest.join("root.txt")).unwrap(), b"root");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_unsafe_paths() {
        assert!(safe_relative_path("..\\evil.txt").is_none());
        assert!(safe_relative_path("/abs.txt").is_none());
        assert!(safe_relative_path("C:\\evil.txt").is_none());
        assert_eq!(
            safe_relative_path("meshes\\a.nif").unwrap(),
            PathBuf::from("meshes").join("a.nif")
        );
    }
}