//! 下载项 N 网来源的持久化存储（`<数据根>/cache/download_sources.ini`）。
//!
//! 下载器完成下载时记录 `modid` / 来源 URL / 名称 / 版本；安装模组时写回目标模组
//! `meta.ini`，同时用于后续安装的 N 网 ID 重复检测。之前来源只保存在运行内存，
//! 管理器重启（或切换实例重开）后未安装下载项的 N 网信息会丢失，导致无法按 N 网 ID
//! 识别已安装模组；这里把同一份 `DownloadMeta` 表以单文件原子持久化，重启后恢复。
//!
//! 文件格式：每行一条记录，6 个百分号编码字段，制表符分隔，第一条以 `#` 开头为注释：
//! `文件名小写<TAB>url<TAB>mod_id<TAB>mod_name<TAB>author<TAB>version`。
//! 选择百分号编码是为了让文件名/名称中的换行、制表符、中文等都能无损往返，且不引入
//! 额外依赖。

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mossc_core::atomic::AtomicStore;

use crate::model::DownloadMeta;

const HEADER: &str = "# MOSSC download sources v1";

pub fn store_path(root: &Path) -> PathBuf {
    root.join("cache").join("download_sources.ini")
}

fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = [bytes[i + 1], bytes[i + 2]];
            if let Ok(s) = std::str::from_utf8(&hex) {
                if let Ok(v) = u8::from_str_radix(s, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn opt(value: &str) -> Option<String> {
    let decoded = decode(value);
    (!decoded.is_empty()).then_some(decoded)
}

/// 读取持久化的下载来源表（键为小写文件名）。文件不存在或损坏时返回空表。
pub fn load(root: &Path) -> BTreeMap<String, DownloadMeta> {
    let Ok(bytes) = fs::read(store_path(root)) else {
        return BTreeMap::new();
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 6 {
            continue;
        }
        let file = decode(fields[0]).trim().to_ascii_lowercase();
        if file.is_empty() {
            continue;
        }
        out.insert(
            file,
            DownloadMeta {
                url: opt(fields[1]),
                mod_id: opt(fields[2]),
                mod_name: opt(fields[3]),
                author: opt(fields[4]),
                version: opt(fields[5]),
            },
        );
    }
    out
}

/// 原子保存下载来源表（内容未变化时 `AtomicStore` 会跳过写盘）。
pub fn save(root: &Path, sources: &BTreeMap<String, DownloadMeta>) -> io::Result<()> {
    let mut text = String::from(HEADER);
    text.push('\n');
    for (file, meta) in sources {
        let fields = [
            encode(&file.to_ascii_lowercase()),
            encode(meta.url.as_deref().unwrap_or("")),
            encode(meta.mod_id.as_deref().unwrap_or("")),
            encode(meta.mod_name.as_deref().unwrap_or("")),
            encode(meta.author.as_deref().unwrap_or("")),
            encode(meta.version.as_deref().unwrap_or("")),
        ];
        text.push_str(&fields.join("\t"));
        text.push('\n');
    }
    AtomicStore::save(&store_path(root), text.as_bytes()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_sources_roundtrip_unicode_and_special_names() {
        let root = std::env::temp_dir().join(format!(
            "mossc-download-sources-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let mut sources = BTreeMap::new();
        sources.insert(
            "open shaders 180419 2.29.0 2026-12-22t15-02z yljyubi1k.7z".to_owned(),
            DownloadMeta {
                url: Some("https://www.nexusmods.com/skyrimspecialedition/mods/180419".into()),
                mod_id: Some("180419".into()),
                mod_name: Some("Open Shaders".into()),
                author: Some("作者\t名".into()),
                version: Some("2.29.0".into()),
            },
        );
        save(&root, &sources).unwrap();
        let loaded = load(&root);
        assert_eq!(loaded, sources);
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}
