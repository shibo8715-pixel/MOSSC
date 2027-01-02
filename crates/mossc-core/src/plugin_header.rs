//! TES4 插件头只读解析（`.esm` / `.esp` / `.esl`，含 ESL 标志的 ESPFE）。
//!
//! 只读开头的 `TES4` 记录：24 字节记录头 + `dataSize` 字节子记录；支持 `XXXX` 扩展长度、
//! `HEDR` 版本/记录数、`CNAM` 作者、`SNAM` 描述、`MAST` master 列表。
//! **不解析 BSA/BA2**，也不扫描后续记录。

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// TES4 记录头固定大小。
pub const RECORD_HEADER_SIZE: usize = 24;
/// `MAST`/`CNAM`/`SNAM` 等 zstring 的最大合理长度（防止损坏文件撑爆内存）。
const MAX_SUBRECORD_DATA: usize = 16 * 1024 * 1024;
/// TES4 记录 flag：ESM（master）。
pub const FLAG_MASTER: u32 = 0x0000_0001;
/// TES4 记录 flag：ESL（light master）。
pub const FLAG_LIGHT: u32 = 0x0000_0200;

/// 解析错误（中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderError {
    Io(String),
    TooShort(usize),
    BadSignature([u8; 4]),
    TruncatedData { declared: usize, available: usize },
    TruncatedSubrecord { offset: usize },
    BadXxxxSize(u16),
    TooLarge(usize),
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeaderError::Io(m) => write!(f, "读取插件头失败：{m}"),
            HeaderError::TooShort(n) => write!(f, "插件文件过短（{n} 字节），不足 24 字节记录头"),
            HeaderError::BadSignature(sig) => write!(
                f,
                "不是 TES4 插件（记录签名应为 TES4，实际为 {:?}）",
                String::from_utf8_lossy(sig)
            ),
            HeaderError::TruncatedData { declared, available } => write!(
                f,
                "TES4 记录数据被截断（声明 {declared} 字节，实际只有 {available} 字节）"
            ),
            HeaderError::TruncatedSubrecord { offset } => {
                write!(f, "TES4 子记录在偏移 {offset} 处被截断")
            }
            HeaderError::BadXxxxSize(n) => write!(f, "XXXX 扩展长度子记录大小异常（{n}，应为 4）"),
            HeaderError::TooLarge(n) => write!(f, "TES4 记录数据过大（{n} 字节），拒绝解析"),
        }
    }
}

impl std::error::Error for HeaderError {}

/// 解析得到的 TES4 记录头信息。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginHeader {
    /// 记录 flag 原始值（bit0=ESM，bit9=ESL）。
    pub flags: u32,
    /// TES4 记录头中的 Form Version（天际特别版常规记录为 44，旧版天际为 43；缺失或为 0 表示未标注）。
    pub form_version: u16,
    /// `HEDR` 中的格式版本（Skyrim SE 通常为 1.71）。
    pub version: f32,
    /// `HEDR` 中的记录数量。
    pub num_records: u32,
    /// `HEDR` 中的下一个可用对象 ID。
    pub next_object_id: u32,
    /// `CNAM` 作者。
    pub author: Option<String>,
    /// `SNAM` 描述。
    pub description: Option<String>,
    /// `MAST` master 文件名列表（按出现顺序）。
    pub masters: Vec<String>,
}

impl PluginHeader {
    /// 是否为 ESM（master flag）。
    pub fn is_master(&self) -> bool {
        self.flags & FLAG_MASTER != 0
    }

    /// 是否带 ESL（light）标志。
    pub fn is_light(&self) -> bool {
        self.flags & FLAG_LIGHT != 0
    }

    /// 从文件读取并解析（只读文件头所需字节）。
    pub fn parse_file(path: &Path) -> Result<Self, HeaderError> {
        let mut file = File::open(path).map_err(|e| HeaderError::Io(e.to_string()))?;
        let mut head = [0u8; RECORD_HEADER_SIZE];
        let mut read = 0usize;
        while read < RECORD_HEADER_SIZE {
            match file.read(&mut head[read..]) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(HeaderError::Io(e.to_string())),
            }
        }
        if read < RECORD_HEADER_SIZE {
            return Err(HeaderError::TooShort(read));
        }
        if &head[0..4] != b"TES4" {
            return Err(HeaderError::BadSignature([head[0], head[1], head[2], head[3]]));
        }
        let data_size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        if data_size > MAX_SUBRECORD_DATA {
            return Err(HeaderError::TooLarge(data_size));
        }
        let mut buf = vec![0u8; RECORD_HEADER_SIZE + data_size];
        buf[..RECORD_HEADER_SIZE].copy_from_slice(&head);
        let mut got = 0usize;
        while got < data_size {
            match file.read(&mut buf[RECORD_HEADER_SIZE + got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(HeaderError::Io(e.to_string())),
            }
        }
        if got < data_size {
            return Err(HeaderError::TruncatedData {
                declared: data_size,
                available: got,
            });
        }
        Self::parse_bytes(&buf)
    }

    /// 从内存字节解析（至少包含完整 TES4 记录）。
    pub fn parse_bytes(data: &[u8]) -> Result<Self, HeaderError> {
        if data.len() < RECORD_HEADER_SIZE {
            return Err(HeaderError::TooShort(data.len()));
        }
        if &data[0..4] != b"TES4" {
            return Err(HeaderError::BadSignature([data[0], data[1], data[2], data[3]]));
        }
        let data_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
        let flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        if data_size > MAX_SUBRECORD_DATA {
            return Err(HeaderError::TooLarge(data_size));
        }
        let available = data.len() - RECORD_HEADER_SIZE;
        if data_size > available {
            return Err(HeaderError::TruncatedData {
                declared: data_size,
                available,
            });
        }
        let payload = &data[RECORD_HEADER_SIZE..RECORD_HEADER_SIZE + data_size];

        let mut header = PluginHeader {
            flags,
            form_version: u16::from_le_bytes([data[20], data[21]]),
            version: 0.0,
            num_records: 0,
            next_object_id: 0,
            author: None,
            description: None,
            masters: Vec::new(),
        };

        let mut pos = 0usize;
        let mut pending_size: Option<usize> = None;
        while pos < payload.len() {
            let entry_start = pos;
            if pos + 6 > payload.len() {
                return Err(HeaderError::TruncatedSubrecord { offset: entry_start });
            }
            let sig = &payload[pos..pos + 4];
            let raw_size = u16::from_le_bytes([payload[pos + 4], payload[pos + 5]]) as usize;
            pos += 6;
            if pending_size.is_none() && sig == b"XXXX" {
                if raw_size != 4 {
                    return Err(HeaderError::BadXxxxSize(raw_size as u16));
                }
                if pos + 4 > payload.len() {
                    return Err(HeaderError::TruncatedSubrecord { offset: entry_start });
                }
                let ext = u32::from_le_bytes([
                    payload[pos],
                    payload[pos + 1],
                    payload[pos + 2],
                    payload[pos + 3],
                ]) as usize;
                pos += 4;
                pending_size = Some(ext);
                continue;
            }
            let size = pending_size.take().unwrap_or(raw_size);
            if pos + size > payload.len() {
                return Err(HeaderError::TruncatedSubrecord { offset: entry_start });
            }
            let body = &payload[pos..pos + size];
            pos += size;
            match sig {
                b"HEDR" if body.len() >= 12 => {
                    header.version = f32::from_le_bytes([body[0], body[1], body[2], body[3]]);
                    header.num_records =
                        u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                    header.next_object_id =
                        u32::from_le_bytes([body[8], body[9], body[10], body[11]]);
                }
                b"CNAM" => header.author = Some(zstring(body)),
                b"SNAM" => header.description = Some(zstring(body)),
                b"MAST" => {
                    let name = zstring(body);
                    if !name.is_empty() {
                        header.masters.push(name);
                    }
                }
                _ => {}
            }
        }
        Ok(header)
    }
}

/// 取 zstring：到第一个 NUL 为止；非法 UTF-8 用替换字符。
fn zstring(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// 构造一个子记录：4 字节签名 + u16 长度 + 数据。
    fn sub(sig: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(sig);
        v.extend_from_slice(&(body.len() as u16).to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    fn mast(name: &str) -> Vec<u8> {
        let mut body = name.as_bytes().to_vec();
        body.push(0);
        sub(b"MAST", &body)
    }

    fn hedr(version: f32, num: u32, next: u32) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&version.to_le_bytes());
        body.extend_from_slice(&num.to_le_bytes());
        body.extend_from_slice(&next.to_le_bytes());
        sub(b"HEDR", &body)
    }

    fn record(flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"TES4");
        v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        v.extend_from_slice(&flags.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes()); // formId
        v.extend_from_slice(&0u16.to_le_bytes()); // timestamp
        v.extend_from_slice(&0u16.to_le_bytes()); // vc info
        v.extend_from_slice(&1u16.to_le_bytes()); // version
        v.extend_from_slice(&0u16.to_le_bytes()); // unknown
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn parses_minimal_esm_record() {
        let mut payload = hedr(1.71, 12345, 0x800);
        payload.extend(sub(b"CNAM", b"Author\0"));
        payload.extend(sub(b"SNAM", b"Some description\0"));
        payload.extend(mast("Skyrim.esm"));
        payload.extend(sub(b"DATA", &[0u8; 8]));
        payload.extend(mast("Update.esm"));
        let bytes = record(FLAG_MASTER, &payload);
        let h = PluginHeader::parse_bytes(&bytes).unwrap();
        assert!(h.is_master());
        assert!(!h.is_light());
        assert_eq!(h.form_version, 1);
        assert!((h.version - 1.71).abs() < 1e-5);
        assert_eq!(h.num_records, 12345);
        assert_eq!(h.next_object_id, 0x800);
        assert_eq!(h.author.as_deref(), Some("Author"));
        assert_eq!(h.description.as_deref(), Some("Some description"));
        assert_eq!(h.masters, vec!["Skyrim.esm", "Update.esm"]);
    }

    #[test]
    fn regular_esp_flags_have_no_master_or_light() {
        let bytes = record(0, &hedr(1.71, 10, 0x800));
        let h = PluginHeader::parse_bytes(&bytes).unwrap();
        assert!(!h.is_master());
        assert!(!h.is_light());
        assert!(h.masters.is_empty());
        assert_eq!(h.author, None);
    }

    #[test]
    fn espfe_has_light_flag_and_esp_has_none() {
        let light = PluginHeader::parse_bytes(&record(FLAG_LIGHT, &hedr(1.71, 1, 0))).unwrap();
        assert!(light.is_light());
        assert!(!light.is_master());
        let regular = PluginHeader::parse_bytes(&record(0, &hedr(1.71, 1, 0))).unwrap();
        assert!(!regular.is_light());
    }

    #[test]
    fn esm_with_light_flag_both_bits() {
        let h = PluginHeader::parse_bytes(&record(FLAG_MASTER | FLAG_LIGHT, &hedr(1.71, 1, 0))).unwrap();
        assert!(h.is_master());
        assert!(h.is_light());
    }

    #[test]
    fn xxxx_extended_size_is_applied_to_following_subrecord() {
        // 用 XXXX 声明一个 >65535 字节的 SNAM（正常 u16 装不下），验证扩展长度生效
        let big_desc = vec![b'A'; 70_000];
        let mut payload = hedr(1.71, 1, 0);
        payload.extend_from_slice(b"XXXX");
        payload.extend_from_slice(&4u16.to_le_bytes());
        payload.extend_from_slice(&(70_000u32 + 1).to_le_bytes());
        payload.extend_from_slice(b"SNAM");
        payload.extend_from_slice(&0u16.to_le_bytes()); // 真实大小放在 XXXX 中
        payload.extend_from_slice(&big_desc);
        payload.push(0);
        payload.extend(mast("Skyrim.esm"));
        let bytes = record(0, &payload);
        let h = PluginHeader::parse_bytes(&bytes).unwrap();
        assert_eq!(h.description.as_ref().map(|s| s.len()), Some(70_000));
        assert_eq!(h.masters, vec!["Skyrim.esm"]);
    }

    #[test]
    fn xxxx_with_bad_size_is_rejected() {
        let mut payload = hedr(1.71, 1, 0);
        payload.extend_from_slice(b"XXXX");
        payload.extend_from_slice(&2u16.to_le_bytes());
        payload.extend_from_slice(&[0u8; 2]);
        let bytes = record(0, &payload);
        assert_eq!(PluginHeader::parse_bytes(&bytes), Err(HeaderError::BadXxxxSize(2)));
    }

    #[test]
    fn rejects_bad_signature_and_short_files() {
        assert_eq!(PluginHeader::parse_bytes(b"TES4"), Err(HeaderError::TooShort(4)));
        let mut bytes = record(0, &hedr(1.71, 1, 0));
        bytes[0..4].copy_from_slice(b"NOPE");
        assert_eq!(
            PluginHeader::parse_bytes(&bytes),
            Err(HeaderError::BadSignature(*b"NOPE"))
        );
    }

    #[test]
    fn rejects_truncated_record_data() {
        let mut bytes = record(0, &hedr(1.71, 1, 0));
        bytes.truncate(bytes.len() - 3);
        match PluginHeader::parse_bytes(&bytes) {
            Err(HeaderError::TruncatedData { declared, available }) => {
                assert_eq!(available + 3, declared);
            }
            other => panic!("预期 TruncatedData，实际 {other:?}"),
        }
    }

    #[test]
    fn rejects_truncated_subrecord() {
        let mut payload = hedr(1.71, 1, 0);
        payload.extend_from_slice(b"MAST");
        payload.extend_from_slice(&50u16.to_le_bytes());
        payload.extend_from_slice(b"abc");
        let bytes = record(0, &payload);
        assert!(matches!(
            PluginHeader::parse_bytes(&bytes),
            Err(HeaderError::TruncatedSubrecord { .. })
        ));
    }

    #[test]
    fn missing_hedr_leaves_defaults_without_error() {
        let payload = mast("Skyrim.esm");
        let h = PluginHeader::parse_bytes(&record(0, &payload)).unwrap();
        assert_eq!(h.version, 0.0);
        assert_eq!(h.num_records, 0);
        assert_eq!(h.masters, vec!["Skyrim.esm"]);
    }

    #[test]
    fn parse_file_reads_real_header_and_ignores_trailing_records() {
        let dir = TempDir::new("header-file");
        let path = dir.path().join("Test.esp");
        let mut bytes = record(0, &{
            let mut p = hedr(1.71, 5, 0x10);
            p.extend(mast("Skyrim.esm"));
            p
        });
        // 追加假的下一条记录（解析器不应读取/校验它）
        bytes.extend_from_slice(b"WEAP\x10\0\0\0");
        std::fs::write(&path, &bytes).unwrap();
        let h = PluginHeader::parse_file(&path).unwrap();
        assert_eq!(h.num_records, 5);
        assert_eq!(h.masters, vec!["Skyrim.esm"]);
        let missing = PluginHeader::parse_file(&dir.path().join("nope.esp")).unwrap_err();
        assert!(matches!(missing, HeaderError::Io(_)));
        assert!(missing.to_string().contains("读取插件头失败"));
    }

    #[test]
    fn parse_file_reports_short_file() {
        let dir = TempDir::new("header-short");
        let path = dir.path().join("Short.esp");
        std::fs::write(&path, b"TES4\0").unwrap();
        assert_eq!(PluginHeader::parse_file(&path), Err(HeaderError::TooShort(5)));
    }

    #[test]
    fn zstring_stops_at_nul_and_handles_invalid_utf8() {
        assert_eq!(zstring(b"abc\0def"), "abc");
        assert_eq!(zstring(b"no-nul"), "no-nul");
        assert_eq!(zstring(&[b'a', 0xFF, b'b', 0]), "a\u{FFFD}b");
    }
}