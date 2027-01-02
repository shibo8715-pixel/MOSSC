//! 一键诊断包：把日志、模组列表、插件顺序、实例信息与系统环境打成单个 ZIP
//! （`<数据根>/diagnostics/MOSSC-diagnostics-<UTC 时间戳>.zip`），方便用户直接提供给排查者。
//!
//! 安全边界：只收集运行日志与白名单配置摘要，**不读取、不写入** `settings.toml`、
//! Agent 凭据文件或实例配置中的未知节/键，因此不会把账号、API Key、Cookie 打进压缩包。

use std::fs;
use std::path::{Path, PathBuf};

use crate::time_util::{unix_now, unix_to_utc};
use crate::zip_store::ZipStore;

/// 诊断包存放目录名（位于数据根下）。
pub const DIAG_DIR: &str = "diagnostics";
/// 单个日志文件进入诊断包的最大字节数（超出则保留末尾部分）。
pub const MAX_LOG_BYTES: usize = 4 * 1024 * 1024;
/// 全部日志进入诊断包的总字节上限。
pub const MAX_TOTAL_LOG_BYTES: usize = 24 * 1024 * 1024;

/// 已收集好的诊断包内容（全部为纯文本/原始字节，不含凭据）。
#[derive(Debug, Clone, Default)]
pub struct DiagContent {
    /// 总体摘要：生成时间、版本、状态统计、依赖检查结论。
    pub summary: String,
    /// 系统环境：操作系统版本、处理器、架构与界面环境。
    pub environment: String,
    /// 实例信息：当前实例/数据根/游戏目录/可执行程序白名单摘要。
    pub instance: String,
    /// 依赖与前置检查结果。
    pub checks: String,
    /// 当前档案文本文件（文件名 → 原始字节），如 modlist.txt / plugins.txt / loadorder.txt。
    pub profile_files: Vec<(String, Vec<u8>)>,
    /// 日志文件（文件名 → 字节，已按大小上限截取）。
    pub log_files: Vec<(String, Vec<u8>)>,
}

/// 打包结果：压缩包路径、条目数与字节数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagPackageResult {
    pub path: PathBuf,
    pub entries: usize,
    pub bytes: u64,
}

/// 当前 UTC 时间的紧凑时间戳（`YYYYMMDD-HHMMSS`），用于诊断包文件名。
pub fn utc_stamp() -> String {
    let (y, mo, d, h, mi, s) = unix_to_utc(unix_now());
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

/// 当前 UTC 时间的 ISO-8601 文本（`YYYY-MM-DDTHH:MM:SSZ`）。
pub fn utc_iso_now() -> String {
    let (y, mo, d, h, mi, s) = unix_to_utc(unix_now());
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// 收集日志目录下的日志文件：按修改时间从新到旧，单文件超限取末尾，
/// 总量超过 [`MAX_TOTAL_LOG_BYTES`] 时停止收集更旧的日志。
pub fn collect_log_files(logs_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let Ok(rd) = fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let mut entries: Vec<(String, PathBuf, u64, std::time::SystemTime)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().into_string().ok() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        entries.push((name, path, meta.len(), modified));
    }
    entries.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.0.cmp(&b.0)));

    let mut out = Vec::new();
    let mut total = 0usize;
    for (name, path, size, _) in entries {
        if total >= MAX_TOTAL_LOG_BYTES {
            break;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        let budget = (MAX_TOTAL_LOG_BYTES - total).min(MAX_LOG_BYTES);
        let payload = if bytes.len() > budget {
            let start = bytes.len() - budget;
            let mut cut = Vec::with_capacity(budget + 64);
            cut.extend_from_slice(
                format!("[日志过长，仅保留末尾 {budget} 字节；原大小 {} 字节]\n", size).as_bytes(),
            );
            cut.extend_from_slice(&bytes[start..]);
            cut
        } else {
            bytes
        };
        total += payload.len();
        out.push((name, payload));
    }
    out
}

/// 生成系统环境摘要文本（操作系统版本、处理器、架构与进程位数）。
pub fn environment_text(app_version: &str, core_version: &str, vfs_version: &str) -> String {
    let env_or = |k: &str| std::env::var(k).unwrap_or_else(|_| "（未知）".to_owned());
    let os_version = crate::platform::windows_version_text();
    let mut lines = vec![
        format!("MOSSC 版本：{app_version}"),
        format!("core 版本：{core_version}"),
        format!("VFS 版本：{vfs_version}"),
        format!("系统内核：{}", std::env::consts::OS),
        format!("处理器架构：{}（进程位宽 {} 位）", env_or("PROCESSOR_ARCHITECTURE"), usize::BITS),
        format!("处理器型号：{}", env_or("PROCESSOR_IDENTIFIER")),
        format!("逻辑处理器数：{}", env_or("NUMBER_OF_PROCESSORS")),
    ];
    if let Some(v) = os_version {
        lines.push(format!("Windows 版本：{v}"));
    }
    lines.join("\n") + "\n"
}


/// 把诊断内容写成 ZIP 到 `<数据根>/diagnostics/`，返回压缩包信息。
///
/// 包内固定结构：
/// - `summary.txt`、`environment.txt`、`instance.txt`、`checks.txt`
/// - `profile/modlist.txt`、`profile/plugins.txt`、`profile/loadorder.txt` 等档案原文
/// - `logs/<日志文件名>`
pub fn write_package(data_root: &Path, content: &DiagContent) -> Result<DiagPackageResult, String> {
    let mut store = ZipStore::new();
    store.add_file("summary.txt", content.summary.as_bytes())?;
    store.add_file("environment.txt", content.environment.as_bytes())?;
    store.add_file("instance.txt", content.instance.as_bytes())?;
    store.add_file("checks.txt", content.checks.as_bytes())?;
    for (name, bytes) in &content.profile_files {
        store.add_file(&format!("profile/{name}"), bytes)?;
    }
    for (name, bytes) in &content.log_files {
        store.add_file(&format!("logs/{name}"), bytes)?;
    }
    let dir = data_root.join(DIAG_DIR);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建诊断目录失败（{}）：{e}", dir.display()))?;
    let stamp = utc_stamp();
    let mut dest = dir.join(format!("MOSSC-diagnostics-{stamp}.zip"));
    let mut seq = 2u32;
    while dest.exists() {
        dest = dir.join(format!("MOSSC-diagnostics-{stamp}-{seq}.zip"));
        seq += 1;
    }
    let entries = store.entry_count();
    let bytes = store.finish(&dest)?;
    Ok(DiagPackageResult {
        path: dest,
        entries,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "mossc-diag-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// 独立解析 store ZIP：返回条目名与内容。
    fn unzip_store(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let sig_eocd = 0x0605_4b50u32.to_le_bytes();
        let eocd = bytes
            .windows(4)
            .rposition(|w| w == sig_eocd)
            .expect("缺少 EOCD");
        let count = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
        let mut pos = u32::from_le_bytes([
            bytes[eocd + 16],
            bytes[eocd + 17],
            bytes[eocd + 18],
            bytes[eocd + 19],
        ]) as usize;
        let mut out = Vec::new();
        for _ in 0..count {
            let size =
                u32::from_le_bytes([bytes[pos + 24], bytes[pos + 25], bytes[pos + 26], bytes[pos + 27]])
                    as usize;
            let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
            let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
            let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
            let local = u32::from_le_bytes([
                bytes[pos + 42],
                bytes[pos + 43],
                bytes[pos + 44],
                bytes[pos + 45],
            ]) as usize;
            let name = String::from_utf8(bytes[pos + 46..pos + 46 + name_len].to_vec()).unwrap();
            let l_name = u16::from_le_bytes([bytes[local + 26], bytes[local + 27]]) as usize;
            let l_extra = u16::from_le_bytes([bytes[local + 28], bytes[local + 29]]) as usize;
            let start = local + 30 + l_name + l_extra;
            out.push((name, bytes[start..start + size].to_vec()));
            pos += 46 + name_len + extra_len + comment_len;
        }
        out
    }

    #[test]
    fn package_contains_all_sections_under_diagnostics_dir() {
        let root = temp_root("pkg");
        let content = DiagContent {
            summary: "摘要内容".into(),
            environment: "环境内容".into(),
            instance: "实例内容".into(),
            checks: "检查内容".into(),
            profile_files: vec![
                ("modlist.txt".into(), b"+A\n".to_vec()),
                ("plugins.txt".into(), b"*A.esp\n".to_vec()),
            ],
            log_files: vec![("usvfs.log".into(), b"log line\n".to_vec())],
        };
        let res = write_package(&root, &content).unwrap();
        assert_eq!(res.entries, 7);
        assert!(res.path.parent().unwrap().ends_with(DIAG_DIR));
        assert!(res.path.file_name().unwrap().to_string_lossy().starts_with("MOSSC-diagnostics-"));
        let bytes = fs::read(&res.path).unwrap();
        assert_eq!(bytes.len() as u64, res.bytes);
        let entries = unzip_store(&bytes);
        let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "summary.txt",
                "environment.txt",
                "instance.txt",
                "checks.txt",
                "profile/modlist.txt",
                "profile/plugins.txt",
                "logs/usvfs.log",
            ]
        );
        assert_eq!(entries[0].1, "摘要内容".as_bytes());
        assert_eq!(entries[4].1, b"+A\n");
        assert_eq!(entries[6].1, b"log line\n");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn second_export_in_same_second_gets_unique_name() {
        let root = temp_root("unique");
        let content = DiagContent::default();
        let a = write_package(&root, &content).unwrap();
        let b = write_package(&root, &content).unwrap();
        assert_ne!(a.path, b.path);
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn collect_log_files_caps_large_files_and_skips_subdirs() {
        let root = temp_root("logs");
        let logs = root.join("logs");
        fs::create_dir_all(logs.join("nested")).unwrap();
        fs::write(logs.join("nested/ignored.log"), b"x").unwrap();
        let big = vec![b'a'; MAX_LOG_BYTES + 1024];
        fs::write(logs.join("big.log"), &big).unwrap();
        fs::write(logs.join("small.log"), b"ok").unwrap();
        let files = collect_log_files(&logs);
        assert_eq!(files.len(), 2);
        for (name, bytes) in &files {
            assert_ne!(name, "nested");
            assert!(bytes.len() <= MAX_LOG_BYTES + 128, "{name} 长度 {}", bytes.len());
        }
        let big_entry = files.iter().find(|(n, _)| n == "big.log").unwrap();
        let head = String::from_utf8_lossy(&big_entry.1[..big_entry.1.len().min(64)]).to_string();
        assert!(head.contains("仅保留末尾"), "{head}");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn environment_text_contains_versions_and_arch() {
        let text = environment_text("1.2.3", "4.5.6", "7.8.9");
        assert!(text.contains("MOSSC 版本：1.2.3"));
        assert!(text.contains("core 版本：4.5.6"));
        assert!(text.contains("VFS 版本：7.8.9"));
        assert!(text.contains("处理器架构："));
        assert!(text.contains("逻辑处理器数："));
    }
}