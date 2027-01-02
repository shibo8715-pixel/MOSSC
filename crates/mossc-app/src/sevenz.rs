//! 原生 7z 解压实现（基于 `sevenz-turbo` 的多线程 LZMA/LZMA2 解码）。
//!
//! 设计要点：
//! - 列表/检查只解析 7z 头，不启动外部进程；
//! - 解压时由 `sevenz-turbo` 并行解码，解出的文件块通过有界队列交给独立写入线程池
//!   并发落盘，避免在 Windows 上逐文件同步写入被安全扫描串行拖慢；
//! - 仅接受经 `validate_archive_entry_path` 校验的相对路径，拒绝符号链接；
//! - 7z 解压全部走原生实现，不支持的压缩方法/加密/损坏归档直接返回错误，不回退系统 bsdtar。

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;

use mossc_core::archive::{
    archive_entry_dest_path, archive_entry_matches_patterns, normalize_archive_entry_name,
    validate_archive_entry_path,
};
use sevenz_turbo::{ArchiveLimits, ArchiveReader, Error as SevenZError, Password};

/// 单个 7z 封装条目（供预览列表统计复用既有过滤规则）。
pub(crate) struct SevenZEntryInfo {
    pub name: String,
    pub is_dir: bool,
}

/// 每个文件/目录写入任务的块通道容量（块大小由解码器决定，通常为数百 KiB）。
const WRITER_CHUNK_QUEUE: usize = 4;

fn worker_threads() -> usize {
    thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

fn limits() -> ArchiveLimits {
    ArchiveLimits::default().rejecting_unsafe_paths()
}

fn take_error(shared: &Arc<Mutex<Option<String>>>) -> Option<String> {
    shared.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn error_snapshot(shared: &Arc<Mutex<Option<String>>>) -> Option<String> {
    shared.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set_error(shared: &Arc<Mutex<Option<String>>>, message: String) {
    let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = Some(message);
    }
}

/// 只解析 7z 头部并返回条目清单（跳过反项/删除标记与空目录名）。
pub(crate) fn list_entries(path: &Path) -> Result<Vec<SevenZEntryInfo>, String> {
    let reader = ArchiveReader::open_with_limits(path, Password::empty(), ArchiveLimits::default())
        .map_err(|e| format!("读取 7z 头失败：{e}"))?;
    let mut out = Vec::new();
    for entry in &reader.archive().files {
        if entry.is_anti_item() {
            continue;
        }
        let raw = entry.name();
        let trimmed = raw.trim_end_matches(['/', '\\']);
        if trimmed.is_empty() {
            continue;
        }
        validate_archive_entry_path(trimmed)?;
        let normalized = normalize_archive_entry_name(raw);
        out.push(SevenZEntryInfo {
            name: normalized,
            is_dir: entry.is_directory(),
        });
    }
    Ok(out)
}

/// 预览阶段只取出单个 FOMOD 配置条目；读到目标后立即停止。
pub(crate) fn extract_entry(archive: &Path, dest: &Path, entry: &str) -> Result<(), String> {
    let target = entry.replace('\\', "/");
    let target = target.trim_matches('/');
    let mut reader =
        ArchiveReader::open_with_limits(archive, Password::empty(), limits())
            .map_err(|e| format!("打开 7z 失败：{e}"))?;
    reader.set_threads(worker_threads() as u32);
    let mut found = false;
    reader
        .for_each_entries_direct(|item, input| {
            if item.is_anti_item() || item.is_directory() {
                return Ok(true);
            }
            let normalized = normalize_archive_entry_name(item.name());
            if normalized != target {
                return Ok(true);
            }
            let path = archive_entry_dest_path(dest, item.name())
                .map_err(|e| SevenZError::Other(e.into()))?;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(SevenZError::from)?;
            }
            let mut file = File::create(&path).map_err(SevenZError::from)?;
            input.write_rest(&mut file).map_err(SevenZError::from)?;
            found = true;
            Ok(false)
        })
        .map_err(|e| format!("读取 FOMOD 配置失败（7z）：{e}"))?;
    if !found {
        return Err(format!("7z 中不存在条目：{entry}"));
    }
    Ok(())
}

enum WriteJob {
    Dir {
        path: PathBuf,
    },
    File {
        path: PathBuf,
        rx: Receiver<Vec<u8>>,
        size: u64,
    },
}

fn writer_loop(
    jobs: Arc<Mutex<Receiver<WriteJob>>>,
    shared_error: Arc<Mutex<Option<String>>>,
) {
    loop {
        let job = {
            let guard = jobs.lock().unwrap_or_else(|e| e.into_inner());
            guard.recv()
        };
        let Ok(job) = job else {
            return;
        };
        if error_snapshot(&shared_error).is_some() {
            drop(job);
            continue;
        }
        match job {
            WriteJob::Dir { path } => {
                if let Err(e) = fs::create_dir_all(&path) {
                    set_error(
                        &shared_error,
                        format!("创建目录失败 {}：{e}", path.display()),
                    );
                }
            }
            WriteJob::File { path, rx, size } => {
                if let Some(parent) = path.parent() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        set_error(
                            &shared_error,
                            format!("创建目录失败 {}：{e}", parent.display()),
                        );
                        continue;
                    }
                }
                let mut file = match File::create(&path) {
                    Ok(file) => file,
                    Err(e) => {
                        set_error(
                            &shared_error,
                            format!("创建文件失败 {}：{e}", path.display()),
                        );
                        continue;
                    }
                };
                let mut written = 0u64;
                loop {
                    match rx.recv() {
                        Ok(chunk) => {
                            if let Err(e) = file.write_all(&chunk) {
                                set_error(
                                    &shared_error,
                                    format!("写入文件失败 {}：{e}", path.display()),
                                );
                                break;
                            }
                            written += chunk.len() as u64;
                        }
                        Err(_) => break,
                    }
                }
                if error_snapshot(&shared_error).is_some() {
                    continue;
                }
                if written != size {
                    set_error(
                        &shared_error,
                        format!(
                            "写入文件不完整 {}：期望 {size} 字节，实际 {written} 字节",
                            path.display()
                        ),
                    );
                }
            }
        }
    }
}

struct ChunkWriter {
    tx: SyncSender<Vec<u8>>,
}

impl Write for ChunkWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.tx.send(buf.to_vec()).map_err(|_| {
            io::Error::new(io::ErrorKind::BrokenPipe, "7z 文件写入线程已停止")
        })?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 解压 7z 到 `dest`：`patterns` 非空时只写出匹配的目录前缀/文件，并回调已处理条目进度。
pub(crate) fn extract_with_progress(
    archive: &Path,
    dest: &Path,
    patterns: &[String],
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    let mut reader =
        ArchiveReader::open_with_limits(archive, Password::empty(), limits())
            .map_err(|e| format!("打开 7z 失败：{e}"))?;
    reader.set_threads(worker_threads() as u32);

    let progress_total = {
        let mut count = 0usize;
        for item in &reader.archive().files {
            if item.is_anti_item() || item.is_directory() {
                continue;
            }
            let normalized = normalize_archive_entry_name(item.name());
            if normalized.is_empty() {
                continue;
            }
            if archive_entry_matches_patterns(&normalized, patterns) {
                count += 1;
            }
        }
        count.max(1)
    };

    fs::create_dir_all(dest).map_err(|e| format!("创建解压目录失败：{e}"))?;

    let writer_count = worker_threads();
    let (job_tx, job_rx) = mpsc::sync_channel::<WriteJob>((writer_count * 2).max(4));
    let job_rx = Arc::new(Mutex::new(job_rx));
    let shared_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let mut handles = Vec::with_capacity(writer_count);
    for i in 0..writer_count {
        let rx = Arc::clone(&job_rx);
        let errors = Arc::clone(&shared_error);
        match thread::Builder::new()
            .name(format!("mossc-7z-write-{i}"))
            .spawn(move || writer_loop(rx, errors))
        {
            Ok(handle) => handles.push(handle),
            Err(e) => {
                set_error(&shared_error, format!("启动 7z 写入线程失败：{e}"));
                break;
            }
        }
    }
    drop(job_rx);

    let mut done = 0usize;
    let outcome = reader.for_each_entries_direct(|item, input| {
        if let Some(err) = error_snapshot(&shared_error) {
            return Err(SevenZError::Other(err.into()));
        }
        if item.is_anti_item() {
            return Ok(true);
        }
        let raw = item.name();
        let normalized = normalize_archive_entry_name(raw);
        if normalized.is_empty() {
            return Ok(true);
        }
        if !archive_entry_matches_patterns(&normalized, patterns) {
            return Ok(true);
        }
        if item.is_symlink() {
            return Err(SevenZError::Other(
                format!("7z 封装包含符号链接，已拒绝：{raw}").into(),
            ));
        }
        let path = archive_entry_dest_path(dest, raw)
            .map_err(|e| SevenZError::Other(e.into()))?;
        if item.is_directory() {
            job_tx
                .send(WriteJob::Dir { path })
                .map_err(|_| SevenZError::Other("7z 写入线程已停止".into()))?;
            return Ok(true);
        }
        let (chunk_tx, chunk_rx) = mpsc::sync_channel::<Vec<u8>>(WRITER_CHUNK_QUEUE);
        job_tx
            .send(WriteJob::File {
                path,
                rx: chunk_rx,
                size: item.size(),
            })
            .map_err(|_| SevenZError::Other("7z 写入线程已停止".into()))?;
        let mut sink = ChunkWriter { tx: chunk_tx };
        input.write_rest(&mut sink).map_err(SevenZError::from)?;
        drop(sink);
        done += 1;
        on_progress(done.min(progress_total), progress_total);
        Ok(true)
    });
    drop(job_tx);
    for handle in handles {
        if handle.join().is_err() {
            set_error(&shared_error, "7z 文件写入线程异常退出".to_owned());
        }
    }
    if let Some(err) = take_error(&shared_error) {
        return Err(err);
    }
    outcome.map_err(|e| format!("7z 解压失败：{e}"))?;
    if done == 0 && progress_total > 0 {
        on_progress(progress_total, progress_total);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "mossc-sevenz-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn native_sevenz_lists_extracts_selective_patterns_and_single_entry() {
        let root = temp_dir("native");
        let archive = root.join("sample.7z");
        let large = vec![7u8; 64 * 1024];
        {
            let file = File::create(&archive).unwrap();
            let mut writer = sevenz_turbo::ArchiveWriter::new(file).expect("创建 7z 写入器");
            let entries: Vec<(&str, &[u8])> = vec![
                ("Data/Textures/a.dds", b"texture-a"),
                ("Data/Textures/b.dds", large.as_slice()),
                ("Core/plugin.esp", b"plugin-esp"),
                ("Core/Sub/nested.bin", b"nested"),
                ("Core/中文.txt", "你好".as_bytes()),
                ("Optional/unused.esp", b"unused"),
            ];
            for (name, data) in entries {
                writer
                    .push_archive_entry(sevenz_turbo::ArchiveEntry::new_file(name), Some(data))
                    .expect("写入 7z 条目");
            }
            writer.finish().expect("完成 7z 夹具");
        }

        let entries = list_entries(&archive).expect("原生列出 7z");
        assert!(entries.iter().any(|e| e.name == "Core/plugin.esp" && !e.is_dir));
        assert!(entries.iter().any(|e| e.name == "Data/Textures/a.dds" && !e.is_dir));

        let all_dir = root.join("all");
        let mut progress = Vec::new();
        extract_with_progress(&archive, &all_dir, &[], &mut |done, total| {
            progress.push((done, total));
        })
        .expect("原生全量解压");
        assert_eq!(fs::read(all_dir.join("Core/plugin.esp")).unwrap(), b"plugin-esp");
        assert_eq!(
            fs::read(all_dir.join("Data/Textures/b.dds")).unwrap(),
            vec![7u8; 64 * 1024]
        );
        assert_eq!(fs::read(all_dir.join("Core/中文.txt")).unwrap(), "你好".as_bytes());
        let last = *progress.last().expect("应回报解压进度");
        assert_eq!(last.0, last.1, "进度应到达 100%");

        let selective_dir = root.join("selective");
        let patterns = vec!["Core".to_owned(), "Data/Textures/a.dds".to_owned()];
        extract_with_progress(&archive, &selective_dir, &patterns, &mut |_, _| {})
            .expect("原生选择性解压");
        assert_eq!(
            fs::read(selective_dir.join("Core/plugin.esp")).unwrap(),
            b"plugin-esp"
        );
        assert!(selective_dir.join("Core/Sub/nested.bin").is_file());
        assert!(selective_dir.join("Data/Textures/a.dds").is_file());
        assert!(!selective_dir.join("Data/Textures/b.dds").exists());
        assert!(!selective_dir.join("Optional").exists());

        let entry_dir = root.join("entry");
        extract_entry(&archive, &entry_dir, "Core/plugin.esp").expect("原生单条提取");
        assert_eq!(
            fs::read(entry_dir.join("Core/plugin.esp")).unwrap(),
            b"plugin-esp"
        );

        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}
