//! 原生 ZIP 解压：基于中央目录解析（支持 ZIP64、stored/deflate）与多线程并发解压落盘。
//!
//! - 每个工作线程使用独立文件句柄，按条目并行解压/创建文件，避免外部进程与单线程逐文件写入；
//! - 逐条校验 CRC-32 与解压后字节数，失败中止并清理当前不完整文件；
//! - 仅支持中央目录已校验的 stored(0)/deflate(8) 非加密条目，不再调用系统 bsdtar。

use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use flate2::read::DeflateDecoder;
use mossc_core::archive::{
    archive_entry_dest_path, archive_entry_matches_patterns, normalize_archive_entry_name,
    parse_zip_central_directory, parse_zip_eocd, ZipEntryInfo,
};

fn error_snapshot(shared: &Arc<Mutex<Option<String>>>) -> Option<String> {
    shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_error(shared: &Arc<Mutex<Option<String>>>, message: String) {
    let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(message);
    }
}

fn worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

/// 打开 ZIP 文件并只读取尾部 EOCD 与中央目录（不整包读入内存）。
pub(crate) fn read_zip_entries(path: &Path) -> Result<Vec<ZipEntryInfo>, String> {
    let mut file = File::open(path).map_err(|e| format!("打开 ZIP 失败：{e}"))?;
    let len = file
        .metadata()
        .map_err(|e| format!("读取 ZIP 大小失败：{e}"))?
        .len();
    if len < 22 {
        return Err("不是有效的 ZIP 文件（长度不足）".to_owned());
    }
    let tail_len = len.min(22 + 65535 + 64) as usize;
    file.seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| format!("定位 ZIP 尾部失败：{e}"))?;
    let mut tail = vec![0u8; tail_len];
    file.read_exact(&mut tail)
        .map_err(|e| format!("读取 ZIP 尾部失败：{e}"))?;
    let (entries_total, cd_offset, cd_size) = parse_zip_eocd(&tail)?;
    let end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "ZIP 中央目录越界".to_owned())?;
    if end > len || cd_size > 256 * 1024 * 1024 || entries_total > 100_000 {
        return Err("ZIP 中央目录异常".to_owned());
    }
    file.seek(SeekFrom::Start(cd_offset))
        .map_err(|e| format!("定位 ZIP 中央目录失败：{e}"))?;
    let mut cd = vec![0u8; cd_size as usize];
    file.read_exact(&mut cd)
        .map_err(|e| format!("读取 ZIP 中央目录失败：{e}"))?;
    parse_zip_central_directory(&cd, entries_total)
}

fn local_data_offset(file: &mut File, entry: &ZipEntryInfo) -> Result<u64, String> {
    let header_offset = entry.local_header_offset;
    file.seek(SeekFrom::Start(header_offset))
        .map_err(|e| format!("定位 ZIP 条目 {} 本地头失败：{e}", entry.name))?;
    let mut header = [0u8; 30];
    file.read_exact(&mut header)
        .map_err(|_| format!("ZIP 条目 {} 本地头不完整", entry.name))?;
    if header[0..4] != [0x50, 0x4b, 0x03, 0x04] {
        return Err(format!("ZIP 条目 {} 本地文件头签名无效", entry.name));
    }
    let name_len = u16::from_le_bytes([header[26], header[27]]) as u64;
    let extra_len = u16::from_le_bytes([header[28], header[29]]) as u64;
    header_offset
        .checked_add(30)
        .and_then(|v| v.checked_add(name_len))
        .and_then(|v| v.checked_add(extra_len))
        .ok_or_else(|| format!("ZIP 条目 {} 数据偏移溢出", entry.name))
}

fn extract_payload(
    file: &mut File,
    file_len: u64,
    entry: &ZipEntryInfo,
    dest: &Path,
) -> Result<(), String> {
    let data_offset = local_data_offset(file, entry)?;
    let data_end = data_offset
        .checked_add(entry.compressed_size)
        .ok_or_else(|| format!("ZIP 条目 {} 压缩数据长度溢出", entry.name))?;
    if data_end > file_len {
        return Err(format!("ZIP 条目 {} 压缩数据越界", entry.name));
    }
    file.seek(SeekFrom::Start(data_offset))
        .map_err(|e| format!("定位 ZIP 条目 {} 数据失败：{e}", entry.name))?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("创建 ZIP 解压子目录失败 {}：{e}", parent.display()))?;
    }
    let result = (|| -> Result<(), String> {
        let out = File::create(dest)
            .map_err(|e| format!("创建 ZIP 解压文件失败 {}：{e}", dest.display()))?;
        let mut writer = BufWriter::with_capacity(256 * 1024, out);
        let mut hasher = crc32fast::Hasher::new();
        let mut written = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        let limited = Read::by_ref(file).take(entry.compressed_size);
        match entry.method {
            0 => {
                let mut reader = limited;
                loop {
                    let n = reader
                        .read(&mut buf)
                        .map_err(|e| format!("读取 ZIP 条目 {} 失败：{e}", entry.name))?;
                    if n == 0 {
                        break;
                    }
                    written += n as u64;
                    if written > entry.uncompressed_size {
                        return Err(format!(
                            "ZIP 条目 {} 解压后超过声明大小",
                            entry.name
                        ));
                    }
                    hasher.update(&buf[..n]);
                    writer
                        .write_all(&buf[..n])
                        .map_err(|e| format!("写入 ZIP 解压文件失败 {}：{e}", dest.display()))?;
                }
            }
            8 => {
                let mut decoder = DeflateDecoder::new(limited);
                loop {
                    let n = decoder
                        .read(&mut buf)
                        .map_err(|e| format!("解压 ZIP 条目 {} 失败：{e}", entry.name))?;
                    if n == 0 {
                        break;
                    }
                    written += n as u64;
                    if written > entry.uncompressed_size {
                        return Err(format!(
                            "ZIP 条目 {} 解压后超过声明大小",
                            entry.name
                        ));
                    }
                    hasher.update(&buf[..n]);
                    writer
                        .write_all(&buf[..n])
                        .map_err(|e| format!("写入 ZIP 解压文件失败 {}：{e}", dest.display()))?;
                }
            }
            other => return Err(format!("不支持的 ZIP 压缩方式：{other}")),
        }
        writer
            .flush()
            .map_err(|e| format!("刷新 ZIP 解压文件失败 {}：{e}", dest.display()))?;
        drop(writer);
        if written != entry.uncompressed_size {
            return Err(format!(
                "ZIP 条目 {} 解压大小不符：期望 {}，实际 {written}",
                entry.name, entry.uncompressed_size
            ));
        }
        let actual_crc = hasher.finalize();
        if actual_crc != entry.crc32 {
            return Err(format!(
                "ZIP 条目 {} CRC-32 校验失败",
                entry.name
            ));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

fn extract_one(
    file: &mut File,
    file_len: u64,
    entry: &ZipEntryInfo,
    dest_path: &Path,
) -> Result<(), String> {
    if entry.is_dir {
        fs::create_dir_all(dest_path)
            .map_err(|e| format!("创建 ZIP 解压目录失败 {}：{e}", dest_path.display()))?;
        return Ok(());
    }
    extract_payload(file, file_len, entry, dest_path)
}

/// 预览阶段只取出单个 ZIP 条目（例如 FOMOD `ModuleConfig.xml`）。
pub(crate) fn extract_entry(archive: &Path, dest: &Path, entry: &str) -> Result<(), String> {
    let entries = read_zip_entries(archive)?;
    let target = entry.replace('\\', "/");
    let target = target.trim_matches('/');
    let entry = entries
        .iter()
        .find(|e| !e.is_dir && normalize_archive_entry_name(&e.name).eq_ignore_ascii_case(target))
        .ok_or_else(|| format!("ZIP 中不存在条目：{entry}"))?;
    let dest_path = archive_entry_dest_path(dest, &entry.name)?;
    let mut file = File::open(archive).map_err(|e| format!("打开 ZIP 失败：{e}"))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("读取 ZIP 大小失败：{e}"))?
        .len();
    extract_one(&mut file, file_len, entry, &dest_path)
}

/// 解压 ZIP 到 `dest`：按 CPU 并行度多线程逐条目解压并写盘；`patterns` 非空时只写匹配项。
pub(crate) fn extract_with_progress(
    archive: &Path,
    dest: &Path,
    patterns: &[String],
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    let entries = read_zip_entries(archive)?;
    let mut jobs: Vec<(ZipEntryInfo, PathBuf)> = Vec::new();
    let mut total_files = 0usize;
    for entry in entries {
        let normalized = normalize_archive_entry_name(&entry.name);
        if normalized.is_empty() {
            continue;
        }
        if !archive_entry_matches_patterns(&normalized, patterns) {
            continue;
        }
        let path = archive_entry_dest_path(dest, &entry.name)?;
        if !entry.is_dir {
            total_files += 1;
        }
        jobs.push((entry, path));
    }
    fs::create_dir_all(dest).map_err(|e| format!("创建解压目录失败：{e}"))?;
    let total = total_files.max(1);
    if jobs.is_empty() {
        return Ok(());
    }
    let workers = worker_threads().min(jobs.len()).max(1);
    let jobs = Arc::new(jobs);
    let next = Arc::new(AtomicUsize::new(0));
    let errors: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let archive_path = archive.to_path_buf();
    let file_len = fs::metadata(archive)
        .map_err(|e| format!("读取 ZIP 大小失败：{e}"))?
        .len();
    let mut handles = Vec::with_capacity(workers);
    for i in 0..workers {
        let worker_archive = archive_path.clone();
        let worker_jobs = Arc::clone(&jobs);
        let worker_next = Arc::clone(&next);
        let worker_errors = Arc::clone(&errors);
        let worker_done = done_tx.clone();
        let handle = thread::Builder::new()
            .name(format!("mossc-zip-{i}"))
            .spawn(move || {
                let mut file = match File::open(&worker_archive) {
                    Ok(file) => file,
                    Err(e) => {
                        set_error(&worker_errors, format!("打开 ZIP 失败：{e}"));
                        return;
                    }
                };
                loop {
                    if error_snapshot(&worker_errors).is_some() {
                        break;
                    }
                    let idx = worker_next.fetch_add(1, Ordering::Relaxed);
                    let Some((entry, path)) = worker_jobs.get(idx) else {
                        break;
                    };
                    if let Err(e) = extract_one(&mut file, file_len, entry, path) {
                        set_error(&worker_errors, e);
                        break;
                    }
                    if !entry.is_dir {
                        let _ = worker_done.send(());
                    }
                }
            });
        match handle {
            Ok(handle) => handles.push(handle),
            Err(e) => {
                set_error(&errors, format!("启动 ZIP 解压线程失败：{e}"));
                break;
            }
        }
    }
    drop(done_tx);
    let mut done = 0usize;
    while done_rx.recv().is_ok() {
        done += 1;
        on_progress(done.min(total), total);
    }
    for handle in handles {
        if handle.join().is_err() {
            set_error(&errors, "ZIP 解压线程异常退出".to_owned());
        }
    }
    if let Some(err) = error_snapshot(&errors) {
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn crc32(data: &[u8]) -> u32 {
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(data);
        hasher.finalize()
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn build_zip(entries: &[(&str, &[u8], bool)], bad_crc: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, compressed) in entries {
            let method: u16 = if *compressed { 8 } else { 0 };
            let payload = if *compressed { deflate(data) } else { (*data).to_vec() };
            let crc = crc32(data) ^ u32::from(bad_crc);
            let offset = out.len() as u32;
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x800u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&payload);

            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0x800u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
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

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "mossc-zip-native-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn native_zip_extracts_stored_deflate_selective_entry_and_verifies_crc() {
        let root = temp_dir("extract");
        let archive = root.join("sample.zip");
        let large: Vec<u8> = (0..16 * 1024).map(|i| (i % 251) as u8).collect();
        let xml = b"<ModuleConfig/>";
        let bytes = build_zip(
            &[
                ("Data/Textures/deflated.dds", large.as_slice(), true),
                ("Core/plugin.esp", b"plugin", false),
                ("Core/Sub/nested.bin", b"nested", false),
                ("Core/empty.txt", b"", false),
                ("fomod/ModuleConfig.xml", xml.as_slice(), true),
                ("Optional/unused.bin", b"unused", false),
            ],
            false,
        );
        fs::write(&archive, &bytes).unwrap();

        let all_dir = root.join("all");
        let mut progress = Vec::new();
        extract_with_progress(&archive, &all_dir, &[], &mut |done, total| {
            progress.push((done, total));
        })
        .expect("原生 ZIP 全量解压");
        assert_eq!(
            fs::read(all_dir.join("Data/Textures/deflated.dds")).unwrap(),
            large
        );
        assert_eq!(fs::read(all_dir.join("Core/plugin.esp")).unwrap(), b"plugin");
        assert_eq!(fs::read(all_dir.join("Core/empty.txt")).unwrap(), b"");
        assert_eq!(fs::read(all_dir.join("fomod/ModuleConfig.xml")).unwrap(), xml);
        let last = *progress.last().expect("应回报进度");
        assert_eq!(last.0, last.1);

        let selective_dir = root.join("selective");
        let patterns = vec!["Core".to_owned(), "Data/Textures/deflated.dds".to_owned()];
        extract_with_progress(&archive, &selective_dir, &patterns, &mut |_, _| {})
            .expect("原生 ZIP 选择性解压");
        assert!(selective_dir.join("Core/plugin.esp").is_file());
        assert!(selective_dir.join("Core/Sub/nested.bin").is_file());
        assert!(selective_dir.join("Data/Textures/deflated.dds").is_file());
        assert!(!selective_dir.join("Optional/unused.bin").exists());
        assert!(!selective_dir.join("fomod/ModuleConfig.xml").exists());

        let entry_dir = root.join("entry");
        extract_entry(&archive, &entry_dir, "fomod/ModuleConfig.xml").expect("原生 ZIP 单条提取");
        assert_eq!(fs::read(entry_dir.join("fomod/ModuleConfig.xml")).unwrap(), xml);

        let corrupt_archive = root.join("corrupt.zip");
        let corrupt = build_zip(&[("Core/bad.bin", b"payload", true)], true);
        fs::write(&corrupt_archive, &corrupt).unwrap();
        let corrupt_dir = root.join("corrupt");
        let err = extract_with_progress(&corrupt_archive, &corrupt_dir, &[], &mut |_, _| {})
            .expect_err("CRC 不匹配应报错");
        assert!(err.contains("CRC-32"), "{err}");
        assert!(!corrupt_dir.join("Core/bad.bin").exists());

        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}
