//! 极简 ZIP 存储写入器（仅 store 不压缩 + UTF-8 文件名），供一键诊断包写出单个压缩包。
//!
//! 只实现写出所需的最小 ZIP 子集：本地文件头 + 中央目录 + EOCD；不依赖外部命令或网络。

use std::fs;
use std::path::Path;

use crate::time_util::unix_to_utc;

const SIG_LOCAL: u32 = 0x0403_4b50;
const SIG_CENTRAL: u32 = 0x0201_4b50;
const SIG_EOCD: u32 = 0x0605_4b50;
/// 通用标志位：文件名使用 UTF-8。
const FLAG_UTF8: u16 = 0x0800;
const METHOD_STORE: u16 = 0;
const MAX_ENTRIES: usize = 65_535;

struct ZipEntry {
    name: String,
    data: Vec<u8>,
    crc: u32,
}

/// 内存中的 ZIP 存储写入器：逐条添加文件后一次性写出。
#[derive(Default)]
pub struct ZipStore {
    entries: Vec<ZipEntry>,
}

impl ZipStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 添加一个文件；`name` 使用 `/` 分隔的相对路径（不允许绝对路径或 `..`）。
    pub fn add_file(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        if self.entries.len() >= MAX_ENTRIES {
            return Err("压缩包条目数超过上限（65535）".into());
        }
        let name = normalize_entry_name(name)?;
        self.entries.push(ZipEntry {
            name,
            crc: crc32(data),
            data: data.to_vec(),
        });
        Ok(())
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// 组装完整 ZIP 字节（先算好偏移再写入，返回文件内容）。
    pub fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let (dos_time, dos_date) = dos_now();
        let mut out: Vec<u8> = Vec::new();
        let mut offsets: Vec<u32> = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            let offset = u32::try_from(out.len()).map_err(|_| "压缩包超过 4GB 上限".to_owned())?;
            offsets.push(offset);
            let name_bytes = e.name.as_bytes();
            let name_len = u16::try_from(name_bytes.len()).map_err(|_| "文件名过长".to_owned())?;
            let size = u32::try_from(e.data.len()).map_err(|_| "单个文件超过 4GB 上限".to_owned())?;
            push_u32(&mut out, SIG_LOCAL);
            push_u16(&mut out, 20); // version needed
            push_u16(&mut out, FLAG_UTF8);
            push_u16(&mut out, METHOD_STORE);
            push_u16(&mut out, dos_time);
            push_u16(&mut out, dos_date);
            push_u32(&mut out, e.crc);
            push_u32(&mut out, size); // compressed size
            push_u32(&mut out, size); // uncompressed size
            push_u16(&mut out, name_len);
            push_u16(&mut out, 0); // extra field length
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&e.data);
        }
        let cd_offset = u32::try_from(out.len()).map_err(|_| "压缩包超过 4GB 上限".to_owned())?;
        for (e, offset) in self.entries.iter().zip(&offsets) {
            let name_bytes = e.name.as_bytes();
            let name_len = u16::try_from(name_bytes.len()).map_err(|_| "文件名过长".to_owned())?;
            let size = u32::try_from(e.data.len()).map_err(|_| "单个文件超过 4GB 上限".to_owned())?;
            push_u32(&mut out, SIG_CENTRAL);
            push_u16(&mut out, 20); // version made by
            push_u16(&mut out, 20); // version needed
            push_u16(&mut out, FLAG_UTF8);
            push_u16(&mut out, METHOD_STORE);
            push_u16(&mut out, dos_time);
            push_u16(&mut out, dos_date);
            push_u32(&mut out, e.crc);
            push_u32(&mut out, size);
            push_u32(&mut out, size);
            push_u16(&mut out, name_len);
            push_u16(&mut out, 0); // extra length
            push_u16(&mut out, 0); // comment length
            push_u16(&mut out, 0); // disk number start
            push_u16(&mut out, 0); // internal attributes
            push_u32(&mut out, 0); // external attributes
            push_u32(&mut out, *offset);
            out.extend_from_slice(name_bytes);
        }
        let cd_size = u32::try_from(out.len())
            .map_err(|_| "压缩包超过 4GB 上限".to_owned())?
            .saturating_sub(cd_offset);
        let count = u16::try_from(self.entries.len()).map_err(|_| "条目数超过上限".to_owned())?;
        push_u32(&mut out, SIG_EOCD);
        push_u16(&mut out, 0); // this disk
        push_u16(&mut out, 0); // central directory disk
        push_u16(&mut out, count);
        push_u16(&mut out, count);
        push_u32(&mut out, cd_size);
        push_u32(&mut out, cd_offset);
        push_u16(&mut out, 0); // comment length
        Ok(out)
    }

    /// 写出到 `dest`（自动创建上级目录，先写 `.tmp` 再改名，避免半截文件）。
    pub fn finish(self, dest: &Path) -> Result<u64, String> {
        let bytes = self.to_bytes()?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建诊断包目录失败（{}）：{e}", parent.display()))?;
        }
        let tmp = dest.with_extension("zip.tmp");
        fs::write(&tmp, &bytes).map_err(|e| format!("写入诊断包临时文件失败：{e}"))?;
        if let Err(e) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("保存诊断包失败（{}）：{e}", dest.display()));
        }
        Ok(bytes.len() as u64)
    }
}

fn normalize_entry_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().replace('\\', "/");
    let trimmed = trimmed.trim_start_matches('/');
    if trimmed.is_empty() {
        return Err("压缩包条目名不能为空".into());
    }
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') || part.contains('\0') {
            return Err(format!("压缩包条目名不合法：{raw}"));
        }
    }
    Ok(trimmed.to_owned())
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// ZIP 使用的 DOS 时间/日期（UTC，精度 2 秒）。
fn dos_now() -> (u16, u16) {
    let secs = crate::time_util::unix_now();
    let (year, month, day, hour, minute, second) = unix_to_utc(secs);
    let time = ((hour as u16) << 11) | ((minute as u16) << 5) | ((second / 2) as u16);
    let year = (year - 1980).clamp(0, 127) as u16;
    let date = (year << 9) | ((month as u16) << 5) | (day as u16);
    (time, date)
}

/// 标准 IEEE 802.3 CRC-32（ZIP 校验值）。
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 独立的最小 ZIP 解析：返回 (条目名, 内容) 列表（仅解析 store 条目）。
    fn read_store_zip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        assert_eq!(read_u32(bytes, 0), SIG_LOCAL, "缺少本地文件头签名");
        // 通过 EOCD 定位中央目录。
        let eocd = bytes
            .windows(4)
            .rposition(|w| w == SIG_EOCD.to_le_bytes())
            .expect("缺少 EOCD");
        let count = read_u16(bytes, eocd + 10) as usize;
        let cd_offset = read_u32(bytes, eocd + 16) as usize;
        let mut pos = cd_offset;
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(read_u32(bytes, pos), SIG_CENTRAL);
            let method = read_u16(bytes, pos + 10);
            assert_eq!(method, METHOD_STORE);
            let crc = read_u32(bytes, pos + 16);
            let size = read_u32(bytes, pos + 24) as usize;
            let name_len = read_u16(bytes, pos + 28) as usize;
            let extra_len = read_u16(bytes, pos + 30) as usize;
            let comment_len = read_u16(bytes, pos + 32) as usize;
            let local_offset = read_u32(bytes, pos + 42) as usize;
            let name = String::from_utf8(bytes[pos + 46..pos + 46 + name_len].to_vec()).unwrap();
            // 读取本地头并校验数据。
            assert_eq!(read_u32(bytes, local_offset), SIG_LOCAL);
            let local_name_len = read_u16(bytes, local_offset + 26) as usize;
            let local_extra_len = read_u16(bytes, local_offset + 28) as usize;
            let data_start = local_offset + 30 + local_name_len + local_extra_len;
            let data = bytes[data_start..data_start + size].to_vec();
            assert_eq!(crc32(&data), crc, "CRC 不匹配：{name}");
            out.push((name, data));
            pos += 46 + name_len + extra_len + comment_len;
        }
        out
    }

    fn read_u16(b: &[u8], off: usize) -> u16 {
        u16::from_le_bytes([b[off], b[off + 1]])
    }
    fn read_u32(b: &[u8], off: usize) -> u32 {
        u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
    }

    #[test]
    fn crc32_matches_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn stored_zip_roundtrips_utf8_names_and_contents() {
        let mut z = ZipStore::new();
        z.add_file("summary.txt", b"hello\n").unwrap();
        z.add_file("logs/日志.log", "中文内容".as_bytes()).unwrap();
        let bytes = z.to_bytes().unwrap();
        let entries = read_store_zip(&bytes);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "summary.txt");
        assert_eq!(entries[0].1, b"hello\n");
        assert_eq!(entries[1].0, "logs/日志.log");
        assert_eq!(entries[1].1, "中文内容".as_bytes());
    }

    #[test]
    fn rejects_unsafe_entry_names() {
        let mut z = ZipStore::new();
        assert!(z.add_file("../evil.txt", b"x").is_err());
        assert!(z.add_file("a/../../b.txt", b"x").is_err());
        assert!(z.add_file("C:/abs.txt", b"x").is_err());
        assert!(z.add_file("", b"x").is_err());
        assert_eq!(z.entry_count(), 0);
    }
}