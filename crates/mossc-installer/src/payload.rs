//! 安装包负载容器：把主程序与工具可执行文件追加在安装器 exe 尾部。
//!
//! 布局（全部小端）：
//! - 若干条目：`u32 name_len` + UTF-8 相对路径 + `u64 data_len` + 原始字节；
//! - 尾部 16 字节：`MOSSCPK1`（8 字节魔数） + `u64 payload_len`（负载总字节数）。
//!
//! 只接受普通相对路径条目；解析时拒绝绝对路径、`..`、重复条目与越界长度。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::i18n::t;
use crate::trfmt;

pub const MAGIC: &[u8; 8] = b"MOSSCPK1";
pub const FOOTER_LEN: u64 = 16;
const MAX_ENTRIES: usize = 64;
const MAX_NAME_LEN: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadEntry {
    pub name: String,
    pub data: Vec<u8>,
}

/// 校验负载条目名并转换为安全的相对路径。
pub fn safe_relative_path(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > MAX_NAME_LEN || name.contains('\0') {
        return Err(t("安装包条目名称不合法").to_owned());
    }
    let mut out = PathBuf::new();
    for part in name.replace('\\', "/").split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(':') {
            return Err(trfmt!("安装包条目路径不安全：{}", name));
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err(t("安装包条目路径为空").to_owned());
    }
    Ok(out)
}

fn read_u32(payload: &[u8], pos: &mut usize) -> Result<u32, String> {
    let end = pos
        .checked_add(4)
        .ok_or_else(|| t("安装包负载长度溢出").to_owned())?;
    let bytes: [u8; 4] = payload
        .get(*pos..end)
        .ok_or_else(|| t("安装包负载不完整").to_owned())?
        .try_into()
        .map_err(|_| t("安装包负载不完整").to_owned())?;
    *pos = end;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(payload: &[u8], pos: &mut usize) -> Result<u64, String> {
    let end = pos
        .checked_add(8)
        .ok_or_else(|| t("安装包负载长度溢出").to_owned())?;
    let bytes: [u8; 8] = payload
        .get(*pos..end)
        .ok_or_else(|| t("安装包负载不完整").to_owned())?
        .try_into()
        .map_err(|_| t("安装包负载不完整").to_owned())?;
    *pos = end;
    Ok(u64::from_le_bytes(bytes))
}

/// 解析纯负载区（不含尾部 16 字节）。
pub fn parse_payload(payload: &[u8]) -> Result<Vec<PayloadEntry>, String> {
    let mut entries: Vec<PayloadEntry> = Vec::new();
    let mut pos = 0usize;
    while pos < payload.len() {
        if entries.len() >= MAX_ENTRIES {
            return Err(t("安装包条目数量超出限制").to_owned());
        }
        let name_len = read_u32(payload, &mut pos)? as usize;
        if name_len == 0 || name_len > MAX_NAME_LEN {
            return Err(t("安装包条目名称长度不合法").to_owned());
        }
        let name_end = pos
            .checked_add(name_len)
            .ok_or_else(|| t("安装包条目长度溢出").to_owned())?;
        let name_bytes = payload
            .get(pos..name_end)
            .ok_or_else(|| t("安装包条目名称不完整").to_owned())?;
        pos = name_end;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| t("安装包条目名称不是有效 UTF-8").to_owned())?
            .to_owned();
        let _ = safe_relative_path(&name)?;
        if entries.iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
            return Err(trfmt!("安装包条目重复：{}", name));
        }
        let data_len = read_u64(payload, &mut pos)?;
        let data_len_usize = usize::try_from(data_len)
            .map_err(|_| t("安装包条目体积超出当前平台限制").to_owned())?;
        let data_end = pos
            .checked_add(data_len_usize)
            .ok_or_else(|| t("安装包条目长度溢出").to_owned())?;
        let data = payload
            .get(pos..data_end)
            .ok_or_else(|| t("安装包条目数据不完整").to_owned())?
            .to_vec();
        pos = data_end;
        entries.push(PayloadEntry { name, data });
    }
    if entries.is_empty() {
        return Err(t("安装包负载为空").to_owned());
    }
    Ok(entries)
}

/// 读取可执行文件尾部内嵌的安装负载。
pub fn read_payload_from_file(path: &Path) -> Result<Vec<PayloadEntry>, String> {
    let mut file = File::open(path)
        .map_err(|e| trfmt!("无法打开安装程序自身（{}）：{}", path.display(), e))?;
    let file_len = file
        .metadata()
        .map_err(|e| trfmt!("无法读取安装程序信息：{}", e))?
        .len();
    if file_len < FOOTER_LEN {
        return Err(t("安装程序负载缺失：文件过短").to_owned());
    }
    file.seek(SeekFrom::End(-(FOOTER_LEN as i64)))
        .map_err(|e| trfmt!("无法定位安装包尾部：{}", e))?;
    let mut footer = [0u8; 16];
    file.read_exact(&mut footer)
        .map_err(|e| trfmt!("读取安装包尾部失败：{}", e))?;
    if &footer[..8] != MAGIC {
        return Err(t("安装程序负载缺失或已损坏（未找到内嵌负载）").to_owned());
    }
    let payload_len = u64::from_le_bytes(
        footer[8..16]
            .try_into()
            .map_err(|_| t("安装包尾部格式错误").to_owned())?,
    );
    let available = file_len
        .checked_sub(FOOTER_LEN)
        .ok_or_else(|| t("安装包尾部长度错误").to_owned())?;
    if payload_len == 0 || payload_len > available {
        return Err(t("安装包负载长度不合法").to_owned());
    }
    let payload_len_usize = usize::try_from(payload_len)
        .map_err(|_| t("安装包负载超出当前平台限制").to_owned())?;
    file.seek(SeekFrom::Start(available - payload_len))
        .map_err(|e| trfmt!("无法定位安装包负载：{}", e))?;
    let mut payload = vec![0u8; payload_len_usize];
    file.read_exact(&mut payload)
        .map_err(|e| trfmt!("读取安装包负载失败：{}", e))?;
    parse_payload(&payload)
}

#[cfg(test)]
pub fn pack_payload_for_test(entries: &[PayloadEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        out.extend_from_slice(&(entry.name.len() as u32).to_le_bytes());
        out.extend_from_slice(entry.name.as_bytes());
        out.extend_from_slice(&(entry.data.len() as u64).to_le_bytes());
        out.extend_from_slice(&entry.data);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_roundtrip_preserves_entries() {
        let entries = vec![
            PayloadEntry {
                name: "mossc-ui.exe".into(),
                data: vec![1, 2, 3, 4],
            },
            PayloadEntry {
                name: "tools/mossc-cli.exe".into(),
                data: vec![9, 8, 7],
            },
        ];
        let payload = pack_payload_for_test(&entries);
        assert_eq!(parse_payload(&payload).unwrap(), entries);
    }

    #[test]
    fn payload_rejects_unsafe_names_and_corruption() {
        assert!(safe_relative_path("../evil.exe").is_err());
        assert!(safe_relative_path("/abs.exe").is_err());
        assert!(safe_relative_path("C:/evil.exe").is_err());
        assert!(safe_relative_path("tools/../../evil.exe").is_err());
        assert!(safe_relative_path("tools/mossc-cli.exe").is_ok());

        let mut bad = Vec::new();
        bad.extend_from_slice(&9u32.to_le_bytes());
        bad.extend_from_slice(b"../bad.exe");
        bad.extend_from_slice(&0u64.to_le_bytes());
        assert!(parse_payload(&bad).is_err());

        let payload = pack_payload_for_test(&[PayloadEntry {
            name: "a.txt".into(),
            data: b"hello".to_vec(),
        }]);
        assert!(parse_payload(&payload[..payload.len() - 1]).is_err());
        assert!(parse_payload(&[]).is_err());
    }

    #[test]
    fn payload_rejects_duplicate_entries() {
        let payload = pack_payload_for_test(&[
            PayloadEntry {
                name: "tools/a.txt".into(),
                data: b"1".to_vec(),
            },
            PayloadEntry {
                name: "TOOLS/A.TXT".into(),
                data: b"2".to_vec(),
            },
        ]);
        assert!(parse_payload(&payload).is_err());
    }
}