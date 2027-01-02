//! 从 Windows PE 可执行文件中提取应用程序图标，缓存为 `.ico` 供界面显示。
//!
//! 纯 Rust 读取 PE 资源表（RT_GROUP_ICON / RT_ICON），不调用外部进程、不依赖
//! `unsafe` 或额外 crate。任何解析失败都安静返回 `None`，界面回退到通用图标。

use std::fs;
use std::path::Path;

use crate::index::hash_bytes;

const RT_ICON: u32 = 3;
const RT_GROUP_ICON: u32 = 14;

#[derive(Debug, Clone, Copy)]
struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_size: u32,
    raw_ptr: u32,
}

struct PeResources<'a> {
    data: &'a [u8],
    sections: Vec<Section>,
    rsrc_off: usize,
}

/// 返回可执行程序的图标缓存路径（`.ico`）；不存在/无图标/解析失败返回 `None`。
pub fn executable_icon_path(binary: &str, root: &Path) -> Option<String> {
    let path = Path::new(binary);
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut key = Vec::new();
    key.extend_from_slice(binary.as_bytes());
    key.extend_from_slice(&meta.len().to_le_bytes());
    if let Ok(modified) = meta.modified() {
        if let Ok(d) = modified.duration_since(std::time::UNIX_EPOCH) {
            key.extend_from_slice(&d.as_secs().to_le_bytes());
            key.extend_from_slice(&d.subsec_nanos().to_le_bytes());
        }
    }
    let hash = hash_bytes(&key);
    let dir = root.join("cache").join("exe_icons");
    let dest = dir.join(format!("{hash:016x}.ico"));
    if dest.is_file() && fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false) {
        return Some(dest.to_string_lossy().to_string());
    }
    let bytes = fs::read(path).ok()?;
    let ico = extract_icon_ico(&bytes)?;
    fs::create_dir_all(&dir).ok()?;
    let tmp = dir.join(format!(".{hash:016x}.tmp"));
    fs::write(&tmp, &ico).ok()?;
    if fs::rename(&tmp, &dest).is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    Some(dest.to_string_lossy().to_string())
}

/// 从 PE 字节流中提取第一个图标组里最合适的一枚图标，组装为单图 ICO 文件。
pub(crate) fn extract_icon_ico(data: &[u8]) -> Option<Vec<u8>> {
    let pe = PeResources::parse(data)?;
    let group_root = pe.find_id_subdir(0, RT_GROUP_ICON)?;
    let (_, group_name_rel) = pe.first_id_subdir(group_root)?;
    let (group_rva, group_size) = pe.first_data_entry(group_name_rel)?;
    let group = pe.slice_rva(group_rva, group_size)?;
    if group.len() < 6 || read_u16(group, 0)? != 0 || read_u16(group, 2)? != 1 {
        return None;
    }
    let count = read_u16(group, 4)? as usize;
    if count == 0 || count > 256 {
        return None;
    }
    let mut best: Option<GrpEntry> = None;
    for i in 0..count {
        let off = 6 + i * 14;
        if off + 14 > group.len() {
            break;
        }
        let entry = GrpEntry {
            width: group[off],
            height: group[off + 1],
            color_count: group[off + 2],
            reserved: group[off + 3],
            planes: read_u16(group, off + 4)?,
            bit_count: read_u16(group, off + 6)?,
            id: read_u16(group, off + 12)?,
        };
        let take = match best {
            None => true,
            Some(cur) => entry_rank(&entry) < entry_rank(&cur),
        };
        if take {
            best = Some(entry);
        }
    }
    let best = best?;
    let icon_root = pe.find_id_subdir(0, RT_ICON)?;
    let icon_name_rel = pe.find_id_subdir(icon_root, u32::from(best.id))?;
    let (icon_rva, icon_size) = pe.first_data_entry(icon_name_rel)?;
    let icon = pe.slice_rva(icon_rva, icon_size)?;
    if icon.is_empty() {
        return None;
    }
    let size = icon.len() as u32;
    let mut ico = Vec::with_capacity(6 + 16 + icon.len());
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.push(best.width);
    ico.push(best.height);
    ico.push(best.color_count);
    ico.push(best.reserved);
    ico.extend_from_slice(&best.planes.to_le_bytes());
    ico.extend_from_slice(&best.bit_count.to_le_bytes());
    ico.extend_from_slice(&size.to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(icon);
    Some(ico)
}

#[derive(Debug, Clone, Copy)]
struct GrpEntry {
    width: u8,
    height: u8,
    color_count: u8,
    reserved: u8,
    planes: u16,
    bit_count: u16,
    id: u16,
}

/// 越小越优先：优先 48 / 32 / 64 像素，兼顾清晰度与解码开销。
fn entry_rank(e: &GrpEntry) -> (u8, std::cmp::Reverse<u16>) {
    let w = if e.width == 0 { 256u16 } else { u16::from(e.width) };
    let penalty = match w {
        48 => 0,
        32 => 1,
        64 => 2,
        256 => 3,
        128 => 4,
        24 => 5,
        16 => 6,
        _ => 7,
    };
    (penalty, std::cmp::Reverse(w))
}

impl<'a> PeResources<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        if data.len() < 0x40 || &data[0..2] != b"MZ" {
            return None;
        }
        let pe_off = read_u32(data, 0x3C)? as usize;
        if pe_off + 24 > data.len() || &data[pe_off..pe_off + 4] != b"PE\0\0" {
            return None;
        }
        let coff = pe_off + 4;
        let num_sections = read_u16(data, coff + 2)? as usize;
        if num_sections == 0 || num_sections > 256 {
            return None;
        }
        let opt_size = read_u16(data, coff + 16)? as usize;
        let opt = coff + 20;
        if opt + opt_size > data.len() || opt_size < 2 {
            return None;
        }
        let magic = read_u16(data, opt)?;
        let data_dir = match magic {
            0x10B => opt + 96,
            0x20B => opt + 112,
            _ => return None,
        };
        if data_dir + 24 > opt + opt_size {
            return None;
        }
        let rsrc_rva = read_u32(data, data_dir + 16)?;
        if rsrc_rva == 0 {
            return None;
        }
        let sec_start = opt + opt_size;
        if sec_start + num_sections * 40 > data.len() {
            return None;
        }
        let mut sections = Vec::with_capacity(num_sections);
        for i in 0..num_sections {
            let off = sec_start + i * 40;
            sections.push(Section {
                virtual_size: read_u32(data, off + 8)?,
                virtual_address: read_u32(data, off + 12)?,
                raw_size: read_u32(data, off + 16)?,
                raw_ptr: read_u32(data, off + 20)?,
            });
        }
        let mut pe = Self {
            data,
            sections,
            rsrc_off: 0,
        };
        pe.rsrc_off = pe.rva_to_offset(rsrc_rva)? as usize;
        if pe.rsrc_off + 16 > data.len() {
            return None;
        }
        Some(pe)
    }

    fn rva_to_offset(&self, rva: u32) -> Option<u32> {
        for s in &self.sections {
            let span = s.virtual_size.max(s.raw_size);
            let Some(delta) = rva.checked_sub(s.virtual_address) else {
                continue;
            };
            if delta < span && delta < s.raw_size {
                let off = s.raw_ptr.checked_add(delta)?;
                if (off as usize) <= self.data.len() {
                    return Some(off);
                }
            }
        }
        None
    }

    fn slice_rva(&self, rva: u32, size: u32) -> Option<&'a [u8]> {
        let off = self.rva_to_offset(rva)? as usize;
        let end = off.checked_add(size as usize)?;
        if end > self.data.len() {
            return None;
        }
        Some(&self.data[off..end])
    }

    fn dir_slice(&self, rel_off: u32) -> Option<&'a [u8]> {
        let off = self.rsrc_off.checked_add(rel_off as usize)?;
        let end = off.checked_add(16)?;
        if end > self.data.len() {
            return None;
        }
        Some(&self.data[off..end])
    }

    /// 在目录 `dir_rel` 中查找整数 ID 等于 `id` 的子目录项，返回相对资源基址偏移。
    fn find_id_subdir(&self, dir_rel: u32, id: u32) -> Option<u32> {
        for (entry_id, is_dir, offset) in self.dir_entries(dir_rel)? {
            if !is_dir || entry_id != Some(id) {
                continue;
            }
            return Some(offset);
        }
        None
    }

    /// 取目录中第一个“有整数 ID 且指向子目录”的项。
    fn first_id_subdir(&self, dir_rel: u32) -> Option<(u32, u32)> {
        for (entry_id, is_dir, offset) in self.dir_entries(dir_rel)? {
            if let (Some(id), true) = (entry_id, is_dir) {
                return Some((id, offset));
            }
        }
        None
    }

    /// 取目录中第一个数据项 (RVA, size)。
    fn first_data_entry(&self, dir_rel: u32) -> Option<(u32, u32)> {
        for (_, is_dir, rel) in self.dir_entries(dir_rel)? {
            if is_dir {
                continue;
            }
            let off = self.rsrc_off.checked_add(rel as usize)?;
            if off + 16 > self.data.len() {
                continue;
            }
            let rva = read_u32(self.data, off)?;
            let size = read_u32(self.data, off + 4)?;
            return Some((rva, size));
        }
        None
    }

    /// 返回目录项列表：(整数 ID 或 None 表示命名项, 是否子目录, 相对资源基址偏移)。
    fn dir_entries(&self, dir_rel: u32) -> Option<Vec<(Option<u32>, bool, u32)>> {
        let head = self.dir_slice(dir_rel)?;
        let named = read_u16(head, 12)? as usize;
        let ids = read_u16(head, 14)? as usize;
        let total = named.checked_add(ids)?;
        if total == 0 || total > 4096 {
            return None;
        }
        let base = self.rsrc_off.checked_add(dir_rel as usize)?.checked_add(16)?;
        let end = base.checked_add(total.checked_mul(8)?)?;
        if end > self.data.len() {
            return None;
        }
        let mut out = Vec::with_capacity(total);
        for i in 0..total {
            let off = base + i * 8;
            let name_or_id = read_u32(self.data, off)?;
            let data_or_dir = read_u32(self.data, off + 4)?;
            let is_dir = data_or_dir & 0x8000_0000 != 0;
            let offset = data_or_dir & 0x7FFF_FFFF;
            let id = if name_or_id & 0x8000_0000 == 0 {
                Some(name_or_id)
            } else {
                None
            };
            out.push((id, is_dir, offset));
        }
        Some(out)
    }
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let end = off.checked_add(2)?;
    if end > data.len() {
        return None;
    }
    Some(u16::from_le_bytes([data[off], data[off + 1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let end = off.checked_add(4)?;
    if end > data.len() {
        return None;
    }
    Some(u32::from_le_bytes([
        data[off],
        data[off + 1],
        data[off + 2],
        data[off + 3],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    
    #[test]
    fn non_pe_or_truncated_data_returns_none_without_panicking() {
        assert!(extract_icon_ico(b"").is_none());
        assert!(extract_icon_ico(b"not a pe file").is_none());
        assert!(extract_icon_ico(b"MZ").is_none());
        let mut fake = vec![0u8; 0x80];
        fake[0] = b'M';
        fake[1] = b'Z';
        fake[0x3C..0x40].copy_from_slice(&64u32.to_le_bytes());
        fake[64..68].copy_from_slice(b"PE\0\0");
        assert!(extract_icon_ico(&fake).is_none());
    }
}