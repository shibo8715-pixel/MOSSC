//! 只读识别当前游戏可执行文件版本（纯 Rust 解析 PE 资源中的 VS_VERSIONINFO，不使用 unsafe）。
//!
//! 仅用于警告中心的“游戏版本匹配检查”：读取 `SkyrimSE.exe` 的 `VS_FIXEDFILEINFO`
//! 文件版本（例如 `1.6.1170.0`）；解析失败或文件不存在时返回 `None`，不影响其他功能。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 探测游戏目录中的可执行文件版本（优先 `SkyrimSE.exe`）。
pub fn detect_game_version(game_dir: &Path) -> Option<String> {
    for name in ["SkyrimSE.exe", "SkyrimSELauncher.exe"] {
        let path = game_dir.join(name);
        if let Some(version) = file_version(&path) {
            return Some(version);
        }
    }
    None
}

/// 读取指定 PE 文件的版本号，格式为 `major.minor.build.revision`。
///
/// 按需定位读取节表与版本资源，不把整个可执行文件（通常数十 MB）读入内存。
pub fn file_version(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    let mut dos = [0u8; 0x40];
    read_exact_at(&mut file, 0, &mut dos)?;
    if &dos[0..2] != b"MZ" {
        return None;
    }
    let pe_offset = u32::from_le_bytes([dos[0x3C], dos[0x3D], dos[0x3E], dos[0x3F]]) as u64;
    if pe_offset < 0x40 || pe_offset > 512 * 1024 * 1024 {
        return None;
    }
    let mut pe_header = [0u8; 24];
    read_exact_at(&mut file, pe_offset, &mut pe_header)?;
    if &pe_header[0..4] != b"PE\0\0" {
        return None;
    }
    let num_sections = u16::from_le_bytes([pe_header[6], pe_header[7]]) as usize;
    let opt_size = u16::from_le_bytes([pe_header[20], pe_header[21]]) as usize;
    if num_sections == 0 || num_sections > 96 || opt_size < 120 {
        return None;
    }
    let opt_offset = pe_offset + 24;
    let mut opt = [0u8; 136];
    read_exact_at(&mut file, opt_offset, &mut opt)?;
    let magic = u16::from_le_bytes([opt[0], opt[1]]);
    let dirs_offset = match magic {
        0x10B => 96usize,
        0x20B => 112usize,
        _ => return None,
    };
    let resource_rva = u32::from_le_bytes([
        opt[dirs_offset + 16],
        opt[dirs_offset + 17],
        opt[dirs_offset + 18],
        opt[dirs_offset + 19],
    ]);
    if resource_rva == 0 {
        return None;
    }
    let sections_offset = opt_offset + opt_size as u64;
    let mut section_bytes = vec![0u8; num_sections * 40];
    read_exact_at(&mut file, sections_offset, &mut section_bytes)?;
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let base = i * 40;
        sections.push(Section {
            virtual_size: le_u32(&section_bytes, base + 8)?,
            virtual_address: le_u32(&section_bytes, base + 12)?,
            raw_size: le_u32(&section_bytes, base + 16)?,
            raw_pointer: le_u32(&section_bytes, base + 20)?,
        });
    }
    let root = rva_to_offset(&sections, resource_rva)?;
    let type_entry = find_resource_dir_entry_stream(&mut file, root, 16)?;
    let data_entry_off = resolve_resource_leaf_stream(&mut file, root, type_entry)?;
    let mut data_entry = [0u8; 8];
    read_exact_at(&mut file, data_entry_off as u64, &mut data_entry)?;
    let version_rva = u32::from_le_bytes([data_entry[0], data_entry[1], data_entry[2], data_entry[3]]);
    let version_size =
        u32::from_le_bytes([data_entry[4], data_entry[5], data_entry[6], data_entry[7]]) as u64;
    let version_off = rva_to_offset(&sections, version_rva)? as u64;
    if version_size < 20 || version_off.checked_add(version_size)? > file_len {
        return None;
    }
    // VS_VERSIONINFO 固定字段只在前 56 字节内，读前 4 KiB 即可覆盖键名与 VS_FIXEDFILEINFO。
    let block_len = version_size.min(4096) as usize;
    let mut block = vec![0u8; block_len];
    read_exact_at(&mut file, version_off, &mut block)?;
    parse_version_block(&block)
}

fn read_exact_at(file: &mut File, offset: u64, buf: &mut [u8]) -> Option<()> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(buf).ok()?;
    Some(())
}

fn le_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let b = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// 在文件指定偏移读取资源目录并查找 RT_VERSION（ID 16）条目。
fn find_resource_dir_entry_stream(file: &mut File, dir_off: usize, match_id: u32) -> Option<u32> {
    let mut header = [0u8; 16];
    read_exact_at(file, dir_off as u64, &mut header)?;
    let named = u16::from_le_bytes([header[12], header[13]]) as usize;
    let ids = u16::from_le_bytes([header[14], header[15]]) as usize;
    let total = named.checked_add(ids)?;
    if total == 0 || total > 4096 {
        return None;
    }
    let mut entries = vec![0u8; total * 8];
    read_exact_at(file, dir_off as u64 + 16, &mut entries)?;
    for i in named..total {
        let off = i * 8;
        let name_or_id = le_u32(&entries, off)?;
        if name_or_id == match_id {
            return le_u32(&entries, off + 4);
        }
    }
    None
}

/// 沿资源目录向下找到第一个数据叶节点，返回数据入口的绝对文件偏移。
fn resolve_resource_leaf_stream(file: &mut File, root: usize, mut node: u32) -> Option<usize> {
    for _ in 0..8 {
        let rel = (node & 0x7FFF_FFFF) as usize;
        let off = root.checked_add(rel)?;
        if node & 0x8000_0000 == 0 {
            return Some(off);
        }
        let mut header = [0u8; 16];
        read_exact_at(file, off as u64, &mut header)?;
        let named = u16::from_le_bytes([header[12], header[13]]) as usize;
        let ids = u16::from_le_bytes([header[14], header[15]]) as usize;
        if named + ids == 0 {
            return None;
        }
        let mut entry = [0u8; 8];
        read_exact_at(file, off as u64 + 16, &mut entry)?;
        node = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
    }
    None
}

fn u16_at(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_size: u32,
    raw_pointer: u32,
}

fn rva_to_offset(sections: &[Section], rva: u32) -> Option<usize> {
    for s in sections {
        let size = s.virtual_size.max(s.raw_size);
        if rva >= s.virtual_address && (rva - s.virtual_address) < size {
            let delta = rva - s.virtual_address;
            if delta >= s.raw_size {
                return None;
            }
            return Some((s.raw_pointer + delta) as usize);
        }
    }
    None
}

/// 解析 PE 字节中的资源版本号；格式不合法时返回 None。
pub fn parse_pe_file_version(data: &[u8]) -> Option<String> {
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return None;
    }
    let pe_offset = u32_at(data, 0x3C)? as usize;
    if data.get(pe_offset..pe_offset.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let coff = pe_offset + 4;
    let num_sections = u16_at(data, coff + 2)? as usize;
    let opt_size = u16_at(data, coff + 16)? as usize;
    let opt = coff + 20;
    let magic = u16_at(data, opt)?;
    let dirs_offset = match magic {
        0x10B => opt + 96,
        0x20B => opt + 112,
        _ => return None,
    };
    let resource_rva = u32_at(data, dirs_offset + 2 * 8)?;
    if resource_rva == 0 {
        return None;
    }
    let sections_offset = opt + opt_size;
    let mut sections = Vec::with_capacity(num_sections);
    for i in 0..num_sections {
        let base = sections_offset + i * 40;
        if base + 40 > data.len() {
            return None;
        }
        sections.push(Section {
            virtual_size: u32_at(data, base + 8)?,
            virtual_address: u32_at(data, base + 12)?,
            raw_size: u32_at(data, base + 16)?,
            raw_pointer: u32_at(data, base + 20)?,
        });
    }
    let root = rva_to_offset(&sections, resource_rva)?;
    // 资源目录：先找类型 ID 16（RT_VERSION），再沿第一项进入语言/数据节点。
    let type_entry = find_resource_dir_entry(data, root, |id| id == 16)?;
    let data_entry_off = resolve_resource_leaf(data, root, type_entry)?;
    let version_rva = u32_at(data, data_entry_off)?;
    let version_size = u32_at(data, data_entry_off + 4)? as usize;
    let version_off = rva_to_offset(&sections, version_rva)?;
    if version_off + version_size > data.len() || version_size < 20 {
        return None;
    }
    parse_version_block(&data[version_off..version_off + version_size])
}

/// 解析 `VS_VERSIONINFO` 块中的 `VS_FIXEDFILEINFO` 版本号。
fn parse_version_block(block: &[u8]) -> Option<String> {
    let value_length = u16_at(block, 2)? as usize;
    if value_length < 52 {
        return None;
    }
    // 键名 "VS_VERSION_INFO"：6 字节头 + 16 个 UTF-16 字符（含结尾 0）。
    let key = b"V\0S\0_\0V\0E\0R\0S\0I\0O\0N\0_\0I\0N\0F\0O\0\0\0";
    if block.get(6..6 + key.len())? != key {
        return None;
    }
    let fixed_off = align4(6 + key.len());
    let fixed = block.get(fixed_off..fixed_off + 16)?;
    let signature = u32::from_le_bytes([fixed[0], fixed[1], fixed[2], fixed[3]]);
    if signature != 0xFEEF04BD {
        return None;
    }
    let ms = u32::from_le_bytes([fixed[8], fixed[9], fixed[10], fixed[11]]);
    let ls = u32::from_le_bytes([fixed[12], fixed[13], fixed[14], fixed[15]]);
    Some(format!(
        "{}.{}.{}.{}",
        ms >> 16,
        ms & 0xFFFF,
        ls >> 16,
        ls & 0xFFFF
    ))
}

/// 在偏移 `dir_off` 的资源目录中按 ID 查找条目，返回值是该目录项中的偏移（高位移位标记保留）。
fn find_resource_dir_entry(
    data: &[u8],
    dir_off: usize,
    match_id: impl Fn(u32) -> bool,
) -> Option<u32> {
    let named = u16_at(data, dir_off + 12)? as usize;
    let ids = u16_at(data, dir_off + 14)? as usize;
    for i in 0..(named + ids) {
        let entry = dir_off + 16 + i * 8;
        let name_or_id = u32_at(data, entry)?;
        let offset_to_data = u32_at(data, entry + 4)?;
        if i >= named && match_id(name_or_id) {
            return Some(offset_to_data);
        }
    }
    None
}

/// 沿资源目录向下找到第一个数据叶节点，返回数据入口的绝对文件偏移。
fn resolve_resource_leaf(data: &[u8], root: usize, mut node: u32) -> Option<usize> {
    for _ in 0..8 {
        let rel = (node & 0x7FFF_FFFF) as usize;
        let off = root.checked_add(rel)?;
        if node & 0x8000_0000 == 0 {
            return Some(off);
        }
        let named = u16_at(data, off + 12)? as usize;
        let ids = u16_at(data, off + 14)? as usize;
        if named + ids == 0 {
            return None;
        }
        // 目录按 ID 升序排列：优先取第一个命名项之后的第一个语言/目录节点。
        let entry = off + 16;
        let _ = named;
        node = u32_at(data, entry + 4)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造最小 PE：1 个 .rsrc 节，内含 RT_VERSION(16) → 语言 1033 → 数据入口 → VS_VERSIONINFO。
    fn synthetic_pe(version: (u16, u16, u16, u16)) -> Vec<u8> {
        let pe_off = 0x80usize;
        let opt_size = 240usize; // PE32+ optional header 基础尺寸（仅用前 130 字节）
        let sections_off = pe_off + 4 + 20 + opt_size;
        let raw_ptr = 0x400usize;
        let mut data = vec![0u8; raw_ptr + 0x400];
        data[0..2].copy_from_slice(b"MZ");
        data[0x3C..0x40].copy_from_slice(&(pe_off as u32).to_le_bytes());
        data[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
        let coff = pe_off + 4;
        data[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes());
        data[coff + 16..coff + 18].copy_from_slice(&(opt_size as u16).to_le_bytes());
        let opt = coff + 20;
        data[opt..opt + 2].copy_from_slice(&0x20Bu16.to_le_bytes());
        let dirs = opt + 112;
        // 资源目录 RVA = 0x1000（映射到 raw_ptr）。
        data[dirs + 16..dirs + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        // .rsrc 节头。
        let sec = sections_off;
        data[sec..sec + 5].copy_from_slice(b".rsrc");
        data[sec + 8..sec + 12].copy_from_slice(&0x400u32.to_le_bytes());
        data[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        data[sec + 16..sec + 20].copy_from_slice(&0x400u32.to_le_bytes());
        data[sec + 20..sec + 24].copy_from_slice(&(raw_ptr as u32).to_le_bytes());

        // 资源根（偏移 0）：仅一个 ID=16 条目 → 子目录（偏移 0x20）。
        let r = raw_ptr;
        data[r + 14..r + 16].copy_from_slice(&1u16.to_le_bytes());
        data[r + 16..r + 20].copy_from_slice(&16u32.to_le_bytes());
        data[r + 20..r + 24].copy_from_slice(&(0x8000_0000u32 | 0x20).to_le_bytes());
        // 语言目录（偏移 0x20）：一个语言条目 → 数据入口（偏移 0x40）。
        let lang = r + 0x20;
        data[lang + 14..lang + 16].copy_from_slice(&1u16.to_le_bytes());
        data[lang + 16..lang + 20].copy_from_slice(&1033u32.to_le_bytes());
        data[lang + 20..lang + 24].copy_from_slice(&0x40u32.to_le_bytes());
        // 数据入口（偏移 0x40）：指向版本数据 RVA 0x1200。
        let de = r + 0x40;
        data[de..de + 4].copy_from_slice(&0x1200u32.to_le_bytes());
        data[de + 4..de + 8].copy_from_slice(&92u32.to_le_bytes());

        // VS_VERSIONINFO 位于 0x1200（文件偏移 raw_ptr + 0x200）。
        let v = r + 0x200;
        data[v..v + 2].copy_from_slice(&92u16.to_le_bytes());
        data[v + 2..v + 4].copy_from_slice(&52u16.to_le_bytes());
        data[v + 4..v + 6].copy_from_slice(&0u16.to_le_bytes());
        let key = b"V\0S\0_\0V\0E\0R\0S\0I\0O\0N\0_\0I\0N\0F\0O\0\0\0";
        data[v + 6..v + 6 + key.len()].copy_from_slice(key);
        let fixed = v + align4(6 + key.len());
        data[fixed..fixed + 4].copy_from_slice(&0xFEEF04BDu32.to_le_bytes());
        let ms = ((version.0 as u32) << 16) | version.1 as u32;
        let ls = ((version.2 as u32) << 16) | version.3 as u32;
        data[fixed + 8..fixed + 12].copy_from_slice(&ms.to_le_bytes());
        data[fixed + 12..fixed + 16].copy_from_slice(&ls.to_le_bytes());
        data
    }

    #[test]
    fn parses_file_version_from_pe_resources() {
        let pe = synthetic_pe((1, 6, 1170, 0));
        assert_eq!(parse_pe_file_version(&pe).as_deref(), Some("1.6.1170.0"));
    }

    #[test]
    fn streams_file_version_without_loading_whole_file() {
        let path = std::env::temp_dir().join(format!(
            "mossc-game-version-{}-{}.exe",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let pe = synthetic_pe((1, 6, 1170, 0));
        std::fs::write(&path, &pe).unwrap();
        assert_eq!(file_version(&path).as_deref(), Some("1.6.1170.0"));
        // 截断为无法容纳资源数据的文件也应安全返回 None。
        std::fs::write(&path, &pe[..0x300]).unwrap();
        assert_eq!(file_version(&path), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn rejects_garbage_and_missing_files() {
        assert_eq!(parse_pe_file_version(b"not a pe"), None);
        let mut pe = synthetic_pe((1, 6, 640, 0));
        // 破坏 VS_FIXEDFILEINFO 签名。
        let v = 0x400 + 0x200 + align4(6 + 32);
        pe[v..v + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(parse_pe_file_version(&pe), None);
        assert_eq!(file_version(Path::new("definitely-not-an-existing-file.exe")), None);
    }
}