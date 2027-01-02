//! N 网模组下载引擎：API 解析、多链路探测、多线程分片下载、进度/速度统计与落盘。
//!
//! 约束：`mossc-app` 不新增第三方网络依赖，也不使用 `unsafe`；HTTPS 请求通过
//! Windows 10/11 自带的 `curl.exe` 子进程完成（隐藏窗口、无用户交互）。
//! 多线程 + 多链路：当 CDN 支持 Range 时把文件切分为最多 6 个分片并发下载，
//! 分片按轮转分配到 `download_link.json` 返回的多条 CDN 链路，失败自动切换下一条链路；
//! 不支持 Range 或文件较小时退化为单连接，仍支持多链路重试。

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::agent::json_escape;
use crate::model::{DownloadPhase, DownloadTaskData};
use crate::nxm::{api_download_link_url, NxmLink};
use crate::tasks::CancelToken;

const API_BASE: &str = "https://api.nexusmods.com/v1";
/// N 网 GraphQL API v2（不占用 REST v1 配额，支持按模组 ID 批量查询版本）。
const GRAPHQL_ENDPOINT: &str = "https://api.nexusmods.com/v2/graphql";
const GRAPHQL_MODS_QUERY: &str = "query ($filter: ModsFilter, $count: Int) { mods(filter: $filter, count: $count) { nodes { modId name version author uploader { name } } } }";
const GRAPHQL_GAME_QUERY: &str =
    "query ($domainName: String!) { game(domainName: $domainName) { id } }";
const GRAPHQL_BATCH_LIMIT: usize = 50;
const MAX_PARTS: usize = 6;
const MIN_RANGE_TOTAL: u64 = 256 * 1024; // 小于 256 KiB 不切分，避免小文件开销
const APP_USER_AGENT: &str = concat!("MOSSC/", env!("CARGO_PKG_VERSION"), " (Windows)");

/// 下载器选项（来自设置：限速 / 失败重试 / 并发队列）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DownloadOptions {
    /// 总限速（KB/s，0 = 不限速）。
    pub speed_limit_kbps: u32,
    /// 失败重试轮数（每个任务至少尝试 1 次）。
    pub retry_count: u32,
}

impl DownloadOptions {
    /// 单连接限速（KB/s）：多分片并发时按连接数均分总限速。
    fn per_connection_limit(&self, connections: usize) -> Option<u32> {
        if self.speed_limit_kbps == 0 {
            None
        } else {
            let n = connections.max(1) as u32;
            Some((self.speed_limit_kbps / n).max(1))
        }
    }
    fn attempts_for(&self, url_count: usize) -> usize {
        url_count.max(1) * self.retry_count.max(1) as usize
    }
}

/// 后台下载任务句柄：服务层保存它并定期读取 `state` 快照驱动界面。
pub struct DownloadHandle {
    pub id: u64,
    pub state: Arc<Mutex<DownloadTaskData>>,
    pub cancel: CancelToken,
}

impl DownloadHandle {
    pub fn snapshot(&self) -> DownloadTaskData {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub fn request_cancel(&self) {
        self.cancel.cancel();
    }
}

/// 启动一个 nxm 链接对应的下载任务（立即返回，后台线程执行解析与下载）。
pub fn spawn_nxm_download(
    root: PathBuf,
    api_key: String,
    task_id: u64,
    link: NxmLink,
    options: DownloadOptions,
) -> DownloadHandle {
    let initial = DownloadTaskData {
        id: task_id,
        mod_id: link.mod_id,
        file_id: link.file_id,
        mod_name: format!("模组 #{}", link.mod_id),
        file_name: format!("文件 #{}", link.file_id),
        version: None,
        phase: DownloadPhase::Queued,
        downloaded: 0,
        total: 0,
        speed_bps: 0,
        connections: 0,
        link_count: 0,
        error: None,
        done: false,
        succeeded: false,
    };
    let state = Arc::new(Mutex::new(initial));
    let cancel = CancelToken::new();
    let worker_state = state.clone();
    let worker_cancel = cancel.clone();
    let _ = thread::Builder::new()
        .name(format!("mossc-download-{task_id}"))
        .spawn(move || {
            set_state(&worker_state, |s| s.phase = DownloadPhase::Resolving);
            let result = run_download(&root, &api_key, task_id, &link, &worker_state, &worker_cancel, options);
            let mut snap = worker_state
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            snap.done = true;
            snap.speed_bps = 0;
            if worker_cancel.is_canceled() {
                snap.phase = DownloadPhase::Canceled;
                snap.succeeded = false;
                snap.error = Some("下载已取消".into());
            } else {
                match result {
                    Ok((file_name, bytes)) => {
                        snap.file_name = file_name;
                        snap.phase = DownloadPhase::Completed;
                        snap.succeeded = true;
                        snap.downloaded = bytes;
                        snap.total = bytes;
                        snap.connections = snap.connections.max(1);
                        snap.error = None;
                    }
                    Err(msg) => {
                        snap.phase = DownloadPhase::Failed;
                        snap.succeeded = false;
                        snap.error = Some(msg);
                    }
                }
            }
        });
    DownloadHandle {
        id: task_id,
        state,
        cancel,
    }
}

fn set_state(state: &Arc<Mutex<DownloadTaskData>>, f: impl FnOnce(&mut DownloadTaskData)) {
    let mut snap = state.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut snap);
}

/// 下载进度/速度节流更新器（由监控循环调用）。
struct ProgressTracker {
    last_time: Instant,
    last_bytes: u64,
    speed: f64,
}

impl ProgressTracker {
    fn new() -> Self {
        Self {
            last_time: Instant::now(),
            last_bytes: 0,
            speed: 0.0,
        }
    }
    fn update(&mut self, state: &Arc<Mutex<DownloadTaskData>>, downloaded: u64, total: u64) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f64();
        if dt >= 0.4 {
            let delta = downloaded.saturating_sub(self.last_bytes);
            let inst = delta as f64 / dt;
            self.speed = if self.speed <= 0.0 {
                inst
            } else {
                self.speed * 0.55 + inst * 0.45
            };
            self.last_time = now;
            self.last_bytes = downloaded;
        }
        let speed_bps = self.speed.max(0.0).round() as u64;
        set_state(state, |s| {
            s.phase = DownloadPhase::Downloading;
            s.downloaded = downloaded;
            if total > 0 {
                s.total = total;
            }
            s.speed_bps = speed_bps;
        });
    }
}

type DownloadOutcome = Result<(String, u64), String>;

/// 单次 curl 调用失败（携带退出码，用于区分可续传的网络中断与不支持续传）。
struct CurlFailure {
    message: String,
    exit_code: Option<i32>,
}

/// 分片下载失败：`range_unsupported` 为 true 时表示服务端忽略 Range 或返回大小异常，
/// 调用方可以安全回退为单连接；网络中断则保留分片文件供“重试下载”断点续传。
struct PartFailure {
    message: String,
    range_unsupported: bool,
}

fn run_download(
    root: &Path,
    api_key: &str,
    _task_id: u64,
    link: &NxmLink,
    state: &Arc<Mutex<DownloadTaskData>>,
    cancel: &CancelToken,
    options: DownloadOptions,
) -> DownloadOutcome {
    let downloads_dir = root.join("downloads");
    fs::create_dir_all(&downloads_dir).map_err(|e| format!("无法创建下载目录：{e}"))?;
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("尚未配置 N 网 API Key".into());
    }
    if api_key.chars().any(|c| c == '\r' || c == '\n') {
        return Err("N 网 API Key 含有非法换行字符".into());
    }

    // 1) 解析元信息（非关键字段失败不阻断下载，真正关键的是 download_link 接口）。
    let mod_info = fetch_mod_info(api_key, &link.game, link.mod_id).unwrap_or_default();
    let file_info = fetch_file_info(api_key, &link.game, link.mod_id, link.file_id).unwrap_or_default();
    if cancel.is_canceled() {
        return Err("下载已取消".into());
    }
    let mod_name = mod_info
        .name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("模组 #{}", link.mod_id));
    let raw_name = file_info
        .file_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("mod_{}_{}.zip", link.mod_id, link.file_id));
    let base_name = sanitize_download_file_name(&raw_name, link.mod_id, link.file_id);
    let dest = unique_destination(&downloads_dir, &base_name);
    let final_name = dest
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| base_name.clone());
    set_state(state, |s| {
        s.mod_name = mod_name.clone();
        s.file_name = final_name.clone();
        s.version = file_info
            .version
            .clone()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
    });

    // 2) 取回 CDN 下载链路列表。
    let links = fetch_download_links(api_key, link)?;
    if links.is_empty() {
        return Err("N 网未返回可用的下载链路（可能文件已下架、需要会员或链接已过期）".into());
    }
    let urls: Vec<String> = links.iter().map(|l| l.url.clone()).collect();
    set_state(state, |s| {
        s.link_count = urls.len() as u32;
    });

    // 3) 并发探测所有 CDN 链路（Range 0-0），优先选择真正支持 Range 且响应最快的链路，
    //    其余链路仅作为失败重试时的备用，避免把所有分片均摊到慢速镜像导致整体被拖慢。
    let (primary_idx, probe) = select_primary_link(&urls);
    let mut ordered_urls = Vec::with_capacity(urls.len());
    if let Some(url) = urls.get(primary_idx) {
        ordered_urls.push(url.clone());
    }
    for (i, url) in urls.iter().enumerate() {
        if i != primary_idx {
            ordered_urls.push(url.clone());
        }
    }
    let known_total = probe.total.filter(|n| *n > 0);
    let supports_ranges = probe.accepts_ranges || probe.status == Some(206);
    let parts = decide_parts(known_total, supports_ranges);
    set_state(state, |s| {
        s.connections = parts as u32;
        s.total = known_total.unwrap_or(0);
    });

    // 4) 准备临时目录（放在 cache 下，避免被下载列表误当成已下载文件）。
    let tmp_dir = root
        .join("cache")
        .join("download_tmp")
        .join(format!("resume-{}-{}", link.mod_id, link.file_id));
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("无法创建下载临时目录：{e}"))?;

    let result = (|| -> DownloadOutcome {
        let mut tracker = ProgressTracker::new();
        let finish_single = |single: &Path, bytes: u64| -> DownloadOutcome {
            validate_downloaded_archive(single, &base_name)?;
            let final_dest = if dest.exists() {
                unique_destination(&downloads_dir, &base_name)
            } else {
                dest.clone()
            };
            let final_name = final_dest
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| base_name.clone());
            move_into_place(single, &final_dest)?;
            set_state(state, |s| {
                s.file_name = final_name.clone();
                s.total = bytes;
            });
            Ok((final_name, bytes))
        };
        if parts > 1 {
            let total = known_total.unwrap_or(0);
            match download_ranged(&ordered_urls, parts, total, &tmp_dir, state, cancel, &mut tracker, options) {
                Ok(actual_bytes) => {
                    set_state(state, |s| s.phase = DownloadPhase::Merging);
                    let merged = tmp_dir.join("merged.bin");
                    merge_parts(&tmp_dir, parts, &merged)?;
                    validate_downloaded_archive(&merged, &base_name)?;
                    // 目标文件名可能被其他并发任务抢占，落盘前再确认一次唯一名。
                    let final_dest = if dest.exists() {
                        unique_destination(&downloads_dir, &base_name)
                    } else {
                        dest.clone()
                    };
                    let final_name = final_dest
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| base_name.clone());
                    move_into_place(&merged, &final_dest)?;
                    set_state(state, |s| s.file_name = final_name.clone());
                    Ok((final_name, actual_bytes))
                }
                Err(err) if cancel.is_canceled() => Err(err.message),
                Err(err) if err.range_unsupported => {
                    // 服务端忽略 Range 或分片响应异常：清理分片后回退到单连接整文件下载。
                    set_state(state, |s| {
                        s.connections = 1;
                        s.downloaded = 0;
                        s.phase = DownloadPhase::Downloading;
                    });
                    let mut fallback_tracker = ProgressTracker::new();
                    let single = tmp_dir.join("single.part");
                    let bytes = download_single(
                        &ordered_urls,
                        &single,
                        total,
                        state,
                        cancel,
                        &mut fallback_tracker,
                        options,
                    )?;
                    finish_single(&single, bytes)
                }
                Err(err) => Err(format!(
                    "分片下载中断（断点文件已保留，可点击“重试下载”续传）：{}",
                    err.message
                )),
            }
        } else {
            let single = tmp_dir.join("single.part");
            let total_hint = known_total.unwrap_or(0);
            let actual_bytes = download_single(
                &ordered_urls,
                &single,
                total_hint,
                state,
                cancel,
                &mut tracker,
                options,
            )?;
            finish_single(&single, actual_bytes)
        }
    })();
    // 成功时清理临时分片；失败/取消时保留断点文件供“重试下载”继续续传；
    // 完整性校验失败说明已落盘内容不可信，清理断点避免下次从损坏文件续传。
    let validation_failed = matches!(&result, Err(msg) if msg.starts_with("下载文件校验失败"));
    if result.is_ok() || validation_failed {
        let _ = mossc_vfs::remove_tree_fast(&tmp_dir);
    }
    if cancel.is_canceled() {
        // 若取消发生在移动之后（极小概率），不删除已落盘文件，但状态按取消处理。
        return Err("下载已取消".into());
    }
    result
}

fn decide_parts(total: Option<u64>, supports_ranges: bool) -> usize {
    if !supports_ranges {
        return 1;
    }
    match total {
        Some(n) if n >= 8 * 1024 * 1024 => MAX_PARTS,
        Some(n) if n >= 2 * 1024 * 1024 => 4,
        Some(n) if n >= MIN_RANGE_TOTAL => 4,
        _ => 1,
    }
}

fn move_into_place(src: &Path, dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("无法创建下载目录：{e}"))?;
    }
    match fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(src, dest).map_err(|e| format!("保存下载文件失败：{e}"))?;
            let _ = fs::remove_file(src);
            Ok(())
        }
    }
}

/// 下载落盘前的完整性校验：对已知归档格式检查目录/头部结构，拒绝明显损坏或不完整的文件。
/// 普通文件（`.exe`、`.bin` 等）不做格式假设，直接通过。
fn validate_downloaded_archive(path: &Path, file_name: &str) -> Result<(), String> {
    let lower = file_name.trim().to_ascii_lowercase();
    if lower.ends_with(".zip") {
        crate::install::inspect_zip_archive_file(path)
            .map(|_| ())
            .map_err(|e| format!("下载文件校验失败（ZIP 结构损坏或不完整）：{e}"))
    } else if lower.ends_with(".7z") {
        crate::sevenz::list_entries(path)
            .map(|_| ())
            .map_err(|e| format!("下载文件校验失败（7Z 头部损坏或不完整）：{e}"))
    } else if lower.ends_with(".rar") {
        let mut file = fs::File::open(path)
            .map_err(|e| format!("下载文件校验失败（无法打开 RAR）：{e}"))?;
        let mut magic = [0u8; 8];
        let mut got = 0usize;
        while got < magic.len() {
            match file.read(&mut magic[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("下载文件校验失败（读取 RAR 失败）：{e}")),
            }
        }
        if got >= 7 && &magic[..7] == b"Rar!\x1a\x07\x00" || got >= 8 && &magic[..8] == b"Rar!\x1a\x07\x01\x00" {
            Ok(())
        } else {
            Err("下载文件校验失败（RAR 文件头不完整或已损坏）".to_owned())
        }
    } else {
        Ok(())
    }
}

fn merge_parts(tmp_dir: &Path, parts: usize, merged: &Path) -> Result<(), String> {
    let mut out = fs::File::create(merged).map_err(|e| format!("创建合并文件失败：{e}"))?;
    let mut buf = vec![0u8; 128 * 1024];
    for i in 0..parts {
        let part = tmp_dir.join(format!("part_{i}.bin"));
        let mut input = fs::File::open(&part)
            .map_err(|e| format!("打开分片 {} 失败：{e}", i + 1))?;
        loop {
            let n = input
                .read(&mut buf)
                .map_err(|e| format!("读取分片 {} 失败：{e}", i + 1))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("写入合并文件失败：{e}"))?;
        }
    }
    out.flush().map_err(|e| format!("刷新合并文件失败：{e}"))?;
    Ok(())
}

fn sum_part_sizes(tmp_dir: &Path, parts: usize) -> u64 {
    let mut total = 0u64;
    for i in 0..parts {
        let part = tmp_dir.join(format!("part_{i}.bin"));
        if let Ok(m) = fs::metadata(&part) {
            total += m.len();
        }
        // 续传中的剩余片段也计入进度，避免界面速度/进度在续传期间停住。
        let rem = tmp_dir.join(format!("part_{i}.rem"));
        if let Ok(m) = fs::metadata(&rem) {
            total += m.len();
        }
    }
    total
}

fn download_ranged(
    urls: &[String],
    parts: usize,
    total: u64,
    tmp_dir: &Path,
    state: &Arc<Mutex<DownloadTaskData>>,
    cancel: &CancelToken,
    tracker: &mut ProgressTracker,
    options: DownloadOptions,
) -> Result<u64, PartFailure> {
    let stop = CancelToken::new();
    let (tx, rx) = mpsc::channel::<(usize, Result<u64, PartFailure>)>();
    let mut handles = Vec::new();
    let base = (total / parts as u64).max(1);
    let per_conn = options.per_connection_limit(parts);
    for i in 0..parts {
        let start = base * i as u64;
        let end = if i + 1 == parts {
            total.saturating_sub(1)
        } else {
            (start + base).saturating_sub(1)
        };
        if start > end {
            let _ = tx.send((i, Ok(0)));
            continue;
        }
        let urls = urls.to_vec();
        let part_path = tmp_dir.join(format!("part_{i}.bin"));
        let stop_clone = stop.clone();
        let tx_part = tx.clone();
        let handle = thread::Builder::new()
            .name(format!("mossc-dl-part-{i}"))
            .spawn(move || {
                let res = download_part(
                    &urls,
                    i,
                    start,
                    end,
                    &part_path,
                    &stop_clone,
                    per_conn,
                    options.retry_count,
                );
                let _ = tx_part.send((i, res));
            })
            .map_err(|e| PartFailure {
                message: format!("启动分片线程失败：{e}"),
                range_unsupported: false,
            })?;
        handles.push(handle);
    }
    let mut completed = 0usize;
    let mut first_err: Option<PartFailure> = None;
    loop {
        thread::sleep(Duration::from_millis(120));
        let downloaded = sum_part_sizes(tmp_dir, parts);
        tracker.update(state, downloaded, total);
        while let Ok((_idx, res)) = rx.try_recv() {
            completed += 1;
            if let Err(e) = res {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
        if first_err.is_some() || cancel.is_canceled() || completed >= parts {
            if first_err.is_some() || cancel.is_canceled() {
                stop.cancel();
            }
            break;
        }
    }
    for h in handles {
        let _ = h.join();
    }
    if cancel.is_canceled() {
        return Err(PartFailure {
            message: "下载已取消".into(),
            range_unsupported: false,
        });
    }
    if let Some(e) = first_err {
        return Err(e);
    }
    while let Ok((_idx, res)) = rx.try_recv() {
        if let Err(e) = res {
            return Err(e);
        }
    }
    let actual = sum_part_sizes(tmp_dir, parts);
    if total > 0 && actual != total {
        return Err(PartFailure {
            message: format!("下载分片总大小不一致：期望 {total} 字节，实际 {actual} 字节"),
            range_unsupported: false,
        });
    }
    Ok(actual)
}

fn append_remaining_part(rem: &Path, part: &Path) -> Result<(), String> {
    let mut out = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(part)
        .map_err(|e| format!("打开分片断点失败：{e}"))?;
    let mut input = fs::File::open(rem).map_err(|e| format!("打开续传片段失败：{e}"))?;
    std::io::copy(&mut input, &mut out).map_err(|e| format!("写入分片断点失败：{e}"))?;
    out.flush().map_err(|e| format!("刷新分片断点失败：{e}"))?;
    Ok(())
}

fn download_part(
    urls: &[String],
    part_idx: usize,
    start: u64,
    end: u64,
    path: &Path,
    stop: &CancelToken,
    limit_kbps: Option<u32>,
    retry_count: u32,
) -> Result<u64, PartFailure> {
    let expected = end.saturating_sub(start) + 1;
    let attempts = urls.len().max(1) * retry_count.max(1) as usize;
    let mut last_err = String::new();
    for attempt in 0..attempts {
        if stop.is_canceled() {
            return Err(PartFailure {
                message: "下载已取消".into(),
                range_unsupported: false,
            });
        }
        let have = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if have == expected {
            return Ok(expected);
        }
        if have > expected {
            let _ = fs::remove_file(path);
        }
        let have = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let fetch_start = start + have;
        let need = end.saturating_sub(fetch_start) + 1;
        let rem_path = path.with_extension("rem");
        let (target, resuming) = if have > 0 {
            let _ = fs::remove_file(&rem_path);
            (rem_path.clone(), true)
        } else {
            (path.to_path_buf(), false)
        };
        let url = &urls[(part_idx + attempt) % urls.len().max(1)];
        // 分片续传不使用 `curl -C -` 与 `-r` 混用，而是把剩余区间下载到独立 .rem 文件，
        // 成功校验后再追加到分片文件，失败也不会破坏已有断点。
        match run_curl_download(url, Some((fetch_start, end)), &target, stop, false, limit_kbps) {
            Ok(()) => {
                let got = fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
                if got == need {
                    if resuming {
                        if let Err(e) = append_remaining_part(&target, path) {
                            let _ = fs::remove_file(&target);
                            last_err = e;
                        } else {
                            let _ = fs::remove_file(&target);
                            let total = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                            if total == expected {
                                return Ok(expected);
                            }
                            last_err = format!(
                                "分片 {} 续传后大小不符：期望 {expected} 字节，实际 {total} 字节",
                                part_idx + 1
                            );
                            let _ = fs::remove_file(path);
                        }
                    } else {
                        return Ok(expected);
                    }
                } else if got > need {
                    // 请求了精确 Range 却收到更多字节：服务端忽略了 Range，回退单连接。
                    let _ = fs::remove_file(&target);
                    return Err(PartFailure {
                        message: format!(
                            "分片 {} 服务端忽略 Range（请求 {need} 字节，返回 {got} 字节）",
                            part_idx + 1
                        ),
                        range_unsupported: true,
                    });
                } else {
                    last_err = format!(
                        "分片 {} 大小不符：期望 {need} 字节，实际 {got} 字节",
                        part_idx + 1
                    );
                    // 下载成功但字节不足时保留已写入的文件，下次从断点继续。
                    if resuming {
                        let _ = fs::remove_file(&target);
                    } else if got == 0 {
                        let _ = fs::remove_file(&target);
                    }
                }
            }
            Err(e) => {
                if stop.is_canceled() {
                    return Err(PartFailure {
                        message: "下载已取消".into(),
                        range_unsupported: false,
                    });
                }
                if e.exit_code == Some(63) {
                    // curl 63：响应体积超过请求的 Range 长度（服务端忽略了 Range 并返回整文件）。
                    let _ = fs::remove_file(&target);
                    return Err(PartFailure {
                        message: format!(
                            "分片 {} 服务端忽略 Range（响应超过请求范围）",
                            part_idx + 1
                        ),
                        range_unsupported: true,
                    });
                }
                last_err = e.message;
                if resuming {
                    // 保留原分片断点，只清理未完成的 .rem 临时片段。
                    let _ = fs::remove_file(&target);
                }
            }
        }
        if attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(((attempt as u64 + 1).min(8)) * 250));
        }
    }
    Err(PartFailure {
        message: format!(
            "分片 {} 下载失败（已尝试 {attempts} 次链路）：{last_err}",
            part_idx + 1
        ),
        range_unsupported: false,
    })
}

fn download_single(
    urls: &[String],
    out_path: &Path,
    total_hint: u64,
    state: &Arc<Mutex<DownloadTaskData>>,
    cancel: &CancelToken,
    tracker: &mut ProgressTracker,
    options: DownloadOptions,
) -> Result<u64, String> {
    let attempts = options.attempts_for(urls.len());
    let limit = options.per_connection_limit(1);
    let mut last_err = String::new();
    for attempt in 0..attempts {
        if cancel.is_canceled() {
            return Err("下载已取消".into());
        }
        let existing = fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
        if total_hint > 0 && existing > total_hint {
            let _ = fs::remove_file(out_path);
        } else if total_hint > 0 && existing == total_hint && existing > 0 {
            return Ok(existing);
        }
        let resume = fs::metadata(out_path).map(|m| m.len() > 0).unwrap_or(false);
        let url = &urls[attempt % urls.len().max(1)];
        match spawn_and_monitor_curl(url, out_path, cancel, state, total_hint, tracker, resume, limit) {
            Ok(len) => return Ok(len),
            Err(e) => {
                if cancel.is_canceled() {
                    return Err("下载已取消".into());
                }
                last_err = e.message;
                // 只有服务端明确不支持续传（curl 33）时才清空残缺文件；
                // 超时/低速断开等网络错误保留断点，下一次重试继续续传。
                if resume && e.exit_code == Some(33) {
                    let _ = fs::remove_file(out_path);
                }
            }
        }
        if attempt + 1 < attempts {
            thread::sleep(Duration::from_millis(((attempt as u64 + 1).min(8)) * 250));
        }
    }
    Err(format!("下载失败（已尝试 {attempts} 次链路；断点文件已保留，可稍后重试续传）：{last_err}"))
}

#[allow(clippy::too_many_arguments)]
fn spawn_and_monitor_curl(
    url: &str,
    out_path: &Path,
    cancel: &CancelToken,
    state: &Arc<Mutex<DownloadTaskData>>,
    total_hint: u64,
    tracker: &mut ProgressTracker,
    resume: bool,
    limit_kbps: Option<u32>,
) -> Result<u64, CurlFailure> {
    let mut cmd = hidden_command(curl_program());
    apply_network_args(&mut cmd);
    cmd.args([
        "-sS",
        "-L",
        "--fail",
        "--max-time",
        "7200",
        "--connect-timeout",
        "12",
        "--speed-limit",
        "1024",
        "--speed-time",
        "20",
        "-A",
        APP_USER_AGENT,
    ]);
    if let Some(kbps) = limit_kbps {
        cmd.arg("--limit-rate").arg(format!("{kbps}k"));
    }
    if resume {
        cmd.arg("-C").arg("-");
    }
    cmd.arg("-o").arg(out_path).arg("--").arg(url);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| CurlFailure {
        message: format!("无法启动系统 curl 下载：{e}（Windows 10 1803 及以上自带 curl.exe）"),
        exit_code: None,
    })?;
    let result = loop {
        if cancel.is_canceled() {
            let _ = child.kill();
            let _ = child.wait();
            break Err(CurlFailure {
                message: "下载已取消（断点已保留）".into(),
                exit_code: None,
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    break Ok(());
                }
                let mut err_text = String::new();
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_string(&mut err_text);
                }
                break Err(CurlFailure {
                    message: format!("curl 退出码 {:?}：{}", status.code(), err_text.trim()),
                    exit_code: status.code(),
                });
            }
            Ok(None) => {
                let downloaded = fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
                tracker.update(state, downloaded, total_hint);
                thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                break Err(CurlFailure {
                    message: format!("等待 curl 进程失败：{e}"),
                    exit_code: None,
                })
            }
        }
    };
    result?;
    let len = fs::metadata(out_path)
        .map(|m| m.len())
        .map_err(|e| CurlFailure {
            message: format!("下载文件未生成：{e}"),
            exit_code: None,
        })?;
    if len == 0 {
        return Err(CurlFailure {
            message: "下载得到的是空文件（可能链路需要重新解析）".into(),
            exit_code: None,
        });
    }
    Ok(len)
}

fn run_curl_download(
    url: &str,
    range: Option<(u64, u64)>,
    out_path: &Path,
    stop: &CancelToken,
    resume: bool,
    limit_kbps: Option<u32>,
) -> Result<(), CurlFailure> {
    let mut cmd = hidden_command(curl_program());
    apply_network_args(&mut cmd);
    cmd.args([
        "-sS",
        "-L",
        "--fail",
        "--max-time",
        "7200",
        "--connect-timeout",
        "12",
        "--speed-limit",
        "1024",
        "--speed-time",
        "20",
        "-A",
        APP_USER_AGENT,
    ]);
    if let Some(kbps) = limit_kbps {
        cmd.arg("--limit-rate").arg(format!("{kbps}k"));
    }
    if resume {
        cmd.arg("-C").arg("-");
    }
    if let Some((start, end)) = range {
        let need = end.saturating_sub(start) + 1;
        // 服务端若忽略 Range 返回整文件，curl 会在下载响应体前因体积超限中止，
        // 调用方据此快速回退单连接，而不是重复下载多份完整文件。
        cmd.arg("--max-filesize").arg(need.to_string());
    }
    cmd.arg("-o").arg(out_path);
    if let Some((start, end)) = range {
        cmd.arg("-r").arg(format!("{start}-{end}"));
    }
    cmd.arg("--").arg(url);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| CurlFailure {
        message: format!("无法启动系统 curl 下载：{e}"),
        exit_code: None,
    })?;
    loop {
        if stop.is_canceled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(CurlFailure {
                message: "下载已取消（断点已保留）".into(),
                exit_code: None,
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                let mut err_text = String::new();
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_string(&mut err_text);
                }
                return Err(CurlFailure {
                    message: format!("curl 退出码 {:?}：{}", status.code(), err_text.trim()),
                    exit_code: status.code(),
                });
            }
            Ok(None) => thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                return Err(CurlFailure {
                    message: format!("等待 curl 进程失败：{e}"),
                    exit_code: None,
                })
            }
        }
    }
}

// ───────────────────────── 文件名与元信息 ─────────────────────────

/// 清理 N 网返回的文件名，防止路径穿越/非法字符；无效时回退为 `mod_{mod_id}_{file_id}.zip`。
pub fn sanitize_download_file_name(raw: &str, mod_id: u64, file_id: u64) -> String {
    let fallback = format!("mod_{mod_id}_{file_id}.zip");
    let trimmed = raw.trim().trim_matches('"');
    let last = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let mut cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    while cleaned.ends_with(' ') || cleaned.ends_with('.') {
        cleaned.pop();
    }
    let cleaned = cleaned.trim_start().chars().take(180).collect::<String>();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return fallback;
    }
    let upper = cleaned.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    if reserved {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

/// 在 downloads 目录下生成不冲突的目标路径（同名时追加 ` (2)`、` (3)`…）。
pub fn unique_destination(dir: &Path, file_name: &str) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(file_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
    let ext = p.extension().and_then(|s| s.to_str());
    for n in 2..=9999u32 {
        let name = match ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let candidate = dir.join(&name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}", std::process::id()))
}


// ───────────────────────── Nexus API（curl + 轻量 JSON） ─────────────────────────

#[derive(Debug, Clone, Default)]
pub struct ModInfo {
    pub name: Option<String>,
    pub author: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FileInfo {
    pub file_name: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadLink {
    pub name: Option<String>,
    pub url: String,
}

pub fn fetch_mod_info(api_key: &str, game: &str, mod_id: u64) -> Result<ModInfo, String> {
    let url = format!("{API_BASE}/games/{game}/mods/{mod_id}.json");
    let text = curl_api_get(&url, api_key)?;
    let value = parse_json(&text).map_err(|e| format!("解析模组信息失败：{e}"))?;
    Ok(ModInfo {
        name: json_str(&value, "name"),
        author: json_str(&value, "author"),
        version: json_str(&value, "version"),
    })
}

pub fn fetch_file_info(
    api_key: &str,
    game: &str,
    mod_id: u64,
    file_id: u64,
) -> Result<FileInfo, String> {
    let url = format!("{API_BASE}/games/{game}/mods/{mod_id}/files/{file_id}.json");
    let text = curl_api_get(&url, api_key)?;
    let value = parse_json(&text).map_err(|e| format!("解析文件信息失败：{e}"))?;
    Ok(FileInfo {
        file_name: json_str(&value, "file_name"),
        version: json_str(&value, "version")
            .or_else(|| json_str(&value, "mod_version")),
    })
}

fn json_u64(value: Option<&JsonValue>) -> Option<u64> {
    match value? {
        JsonValue::Number(n) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as u64),
        JsonValue::Str(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

/// 构建 GraphQL `mods` 批量查询的变量 JSON：
/// 同一字段多值会被服务端 AND，批量查多个模组必须用 OR 分支配对 (`modId`, `gameId`)。
fn graphql_mods_body(game_id: u64, mod_ids: &[u64]) -> String {
    let branches: Vec<String> = mod_ids
        .iter()
        .map(|id| {
            format!(
                "{{\"modId\":[{{\"value\":\"{id}\",\"op\":\"EQUALS\"}}],\"gameId\":[{{\"value\":\"{game_id}\",\"op\":\"EQUALS\"}}]}}"
            )
        })
        .collect();
    let filter = format!("{{\"op\":\"OR\",\"filter\":[{}]}}", branches.join(","));
    let count = mod_ids.len().max(1);
    format!(
        "{{\"query\":\"{}\",\"variables\":{{\"filter\":{},\"count\":{}}}}}",
        json_escape(GRAPHQL_MODS_QUERY),
        filter,
        count
    )
}

/// 解析 GraphQL `mods.nodes` 响应；GraphQL 错误（HTTP 200）转换为中文错误。
fn parse_graphql_mod_nodes(text: &str) -> Result<Vec<(u64, ModInfo)>, String> {
    let value = parse_json(text).map_err(|e| format!("解析 N 网 GraphQL 响应失败：{e}"))?;
    if let Some(errors) = value.get("errors").and_then(JsonValue::as_array) {
        if !errors.is_empty() {
            let messages: Vec<String> = errors
                .iter()
                .filter_map(|e| e.get("message").and_then(JsonValue::as_str))
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
                .collect();
            let joined = if messages.is_empty() {
                "未知错误".to_owned()
            } else {
                messages.join("；")
            };
            return Err(format!("N 网 GraphQL 返回错误：{joined}"));
        }
    }
    let nodes = value
        .get("data")
        .and_then(|d| d.get("mods"))
        .and_then(|m| m.get("nodes"))
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "N 网 GraphQL 响应缺少 data.mods.nodes".to_owned())?;
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let Some(mod_id) = json_u64(node.get("modId")) else {
            continue;
        };
        let author = json_str(node, "author").or_else(|| {
            node.get("uploader")
                .and_then(|u| u.get("name"))
                .and_then(JsonValue::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        });
        out.push((
            mod_id,
            ModInfo {
                name: json_str(node, "name"),
                author,
                version: json_str(node, "version"),
            },
        ));
    }
    Ok(out)
}

/// 带会话缓存的 GraphQL 游戏 domain → 数字 gameId 解析。
fn resolve_game_id(api_key: &str, game: &str) -> Result<u64, String> {
    static CACHE: std::sync::OnceLock<Mutex<BTreeMap<String, u64>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    let key = game.trim().to_ascii_lowercase();
    if let Ok(guard) = cache.lock() {
        if let Some(id) = guard.get(&key) {
            return Ok(*id);
        }
    }
    let body = format!(
        "{{\"query\":\"{}\",\"variables\":{{\"domainName\":\"{}\"}}}}",
        json_escape(GRAPHQL_GAME_QUERY),
        json_escape(&key)
    );
    let text = curl_api_post_json(GRAPHQL_ENDPOINT, api_key, &body)?;
    let value = parse_json(&text).map_err(|e| format!("解析 N 网 GraphQL 游戏信息失败：{e}"))?;
    if let Some(errors) = value.get("errors").and_then(JsonValue::as_array) {
        if let Some(msg) = errors
            .first()
            .and_then(|e| e.get("message"))
            .and_then(JsonValue::as_str)
        {
            return Err(format!("N 网 GraphQL 返回错误：{msg}"));
        }
    }
    let id = value
        .get("data")
        .and_then(|d| d.get("game"))
        .and_then(|g| g.get("id"))
        .and_then(|v| json_u64(Some(v)))
        .ok_or_else(|| format!("N 网 GraphQL 未找到游戏：{game}"))?;
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, id);
    }
    Ok(id)
}

/// 通过 GraphQL v2 批量查询多个模组的最新版本（每批最多 50 个，一次 HTTP 请求）。
/// 返回 `modId → ModInfo`；响应缺失的 ID 由调用方按需回退 REST v1。
pub fn fetch_mod_versions_batch(
    api_key: &str,
    game: &str,
    mod_ids: &[u64],
) -> Result<BTreeMap<u64, ModInfo>, String> {
    let mut unique: Vec<u64> = Vec::new();
    for id in mod_ids {
        if !unique.contains(id) {
            unique.push(*id);
        }
    }
    if unique.is_empty() {
        return Ok(BTreeMap::new());
    }
    let game_id = resolve_game_id(api_key, game)?;
    let mut result = BTreeMap::new();
    for (chunk_idx, chunk) in unique.chunks(GRAPHQL_BATCH_LIMIT).enumerate() {
        if chunk_idx > 0 {
            std::thread::sleep(Duration::from_millis(150));
        }
        let body = graphql_mods_body(game_id, chunk);
        let text = curl_api_post_json(GRAPHQL_ENDPOINT, api_key, &body)?;
        for (mod_id, info) in parse_graphql_mod_nodes(&text)? {
            result.insert(mod_id, info);
        }
    }
    Ok(result)
}

pub fn fetch_download_links(api_key: &str, link: &NxmLink) -> Result<Vec<DownloadLink>, String> {
    let url = api_download_link_url(link);
    let text = curl_api_get(&url, api_key)?;
    parse_download_links(&text)
}

pub fn parse_download_links(text: &str) -> Result<Vec<DownloadLink>, String> {
    let value = parse_json(text).map_err(|e| format!("解析下载链路失败：{e}"))?;
    let items: &[JsonValue] = match &value {
        JsonValue::Array(items) => items.as_slice(),
        JsonValue::Object(_) => {
            // 兼容 v3 格式：{"data":{"links":[...],"expires_at":"..."}} 或 {"links":[...]}。
            if let Some(items) = value
                .get("data")
                .and_then(|d| d.get("links"))
                .and_then(JsonValue::as_array)
            {
                items.as_slice()
            } else if let Some(items) = value.get("links").and_then(JsonValue::as_array) {
                items.as_slice()
            } else if json_link_url(&value).is_some() {
                // 有些错误响应是单对象；能带下载地址则按单项处理。
                std::slice::from_ref(&value)
            } else {
                let msg = json_error_message(&value).unwrap_or_else(|| "返回格式不是下载链路数组".into());
                return Err(format!("N 网未返回下载链路：{msg}"));
            }
        }
        _ => return Err("N 网返回的下载链路格式无法识别".into()),
    };
    let mut out = Vec::new();
    for item in items {
        // 关键兼容点：N 网 v1 接口返回的字段名是大写 `URI`（按接口字段原样读取），
        // 而 v3 文档写的是小写 `url`；两者都接受，避免拿到链路数组却解析为空。
        let Some(url) = json_link_url(item) else {
            continue;
        };
        let url = url.trim().to_owned();
        if url.starts_with("https://") || url.starts_with("http://") {
            out.push(DownloadLink {
                name: item
                    .get("name")
                    .and_then(JsonValue::as_str)
                    .or_else(|| item.get("short_name").and_then(JsonValue::as_str))
                    .map(str::to_owned),
                url,
            });
        }
    }
    Ok(out)
}

fn json_link_url(item: &JsonValue) -> Option<&str> {
    for key in ["URI", "uri", "url", "URL", "Url"] {
        if let Some(s) = item.get(key).and_then(JsonValue::as_str) {
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn json_str(value: &JsonValue, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn json_error_message(value: &JsonValue) -> Option<String> {
    for key in ["error", "message", "detail"] {
        if let Some(s) = value.get(key).and_then(JsonValue::as_str) {
            if !s.trim().is_empty() {
                return Some(s.trim().to_owned());
            }
        }
    }
    None
}

fn curl_program() -> &'static str {
    // 允许高级用户/测试通过环境变量覆盖 curl 路径；默认使用系统 PATH 中的 curl。
    static CURL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CURL.get_or_init(|| {
        if let Some(p) = std::env::var("MOSSC_CURL_EXE")
            .ok()
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
        {
            return p;
        }
        // 优先直接使用系统目录下的 curl.exe（不依赖 PATH 环境变量是否被裁剪）。
        if let Ok(sysroot) = std::env::var("SystemRoot") {
            let candidate = PathBuf::from(&sysroot).join("System32").join("curl.exe");
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
        "curl.exe".to_owned()
    })
    .as_str()
}

use crate::platform::hidden_command;

/// 环境变量里是否已经配置了代理（此时 curl 会自动读取，无需再传 `--proxy`）。
fn env_proxy_configured() -> bool {
    [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ]
    .iter()
    .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

/// 将 Windows 系统代理值归一化为 curl 可用的代理 URL。
///
/// 支持 `127.0.0.1:7897`、`http=host:port;https=host:port;socks=host:port`
/// 与带 `http://` / `socks5://` 前缀的形式。
fn normalize_proxy_server(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut picked: Option<String> = None;
    if raw.contains('=') {
        for part in raw.split(';') {
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let value = v.trim();
            if value.is_empty() {
                continue;
            }
            match key.as_str() {
                "https" => {
                    picked = Some(value.to_owned());
                    break;
                }
                "http" | "socks" => {
                    if picked.is_none() {
                        picked = Some(if key == "socks" && !value.contains("://") {
                            format!("socks5h://{value}")
                        } else {
                            value.to_owned()
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let value = picked.unwrap_or_else(|| raw.to_owned());
    if let Some(rest) = value.strip_prefix("socks://") {
        return Some(format!("socks5h://{rest}"));
    }
    if value.contains("://") {
        Some(value)
    } else {
        Some(format!("http://{value}"))
    }
}

/// 读取 Windows 当前用户的系统代理（Internet Settings）。
fn read_windows_system_proxy() -> Option<String> {
    #[cfg(windows)]
    {
        let out = hidden_command("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut enabled = false;
        let mut server: Option<String> = None;
        for line in text.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 3 {
                continue;
            }
            if cols[0].eq_ignore_ascii_case("ProxyEnable") {
                enabled = cols[2] != "0x0" && cols[2] != "0";
            } else if cols[0].eq_ignore_ascii_case("ProxyServer") {
                server = Some(cols[2..].join(" "));
            }
        }
        if !enabled {
            return None;
        }
        return server.as_deref().and_then(normalize_proxy_server);
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn system_proxy_cached() -> Option<String> {
    // 30 秒缓存：一次下载/测速会启动多个 curl，不必每条都查询一次注册表；
    // 用户中途切换 VPN/系统代理后最多 30 秒生效。
    static CACHE: std::sync::OnceLock<Mutex<Option<(Instant, Option<String>)>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = cache.lock() {
        if let Some((at, value)) = guard.as_ref() {
            if at.elapsed() < Duration::from_secs(30) {
                return value.clone();
            }
        }
        let value = read_windows_system_proxy();
        *guard = Some((Instant::now(), value.clone()));
        value
    } else {
        read_windows_system_proxy()
    }
}

/// 非空白环境代理时返回 Windows 系统代理 URL；所有外部网络请求共用此逻辑。
fn network_proxy() -> Option<String> {
    if env_proxy_configured() {
        None
    } else {
        system_proxy_cached()
    }
}

fn apply_network_args(cmd: &mut Command) {
    if let Some(proxy) = network_proxy() {
        cmd.arg("--proxy").arg(proxy);
    }
}

fn split_curl_status(stdout: &str) -> (String, u16) {
    const MARKER: &str = "\n__MOSSC_HTTP__";
    if let Some(pos) = stdout.rfind(MARKER) {
        let body = stdout[..pos].to_owned();
        let code = stdout[pos + MARKER.len()..]
            .trim()
            .parse::<u16>()
            .unwrap_or(0);
        (body, code)
    } else {
        (stdout.to_owned(), 0)
    }
}

/// 统一的 N 网 HTTP 错误文案；`nxm` 为 true 时针对下载链接语境，否则针对 API Key 校验语境。
fn nexus_http_error(code: u16, hint: &str, nxm: bool) -> String {
    let suffix = if hint.is_empty() {
        String::new()
    } else {
        format!("；{hint}")
    };
    match code {
        401 => "N 网 API Key 无效或已过期（HTTP 401），请在 设置 → Nexus Mods 重新填写 API Key".to_owned(),
        403 if nxm => format!(
            "N 网拒绝访问（HTTP 403）：请确认 API Key 有效、nxm 链接未过期且有权限下载该文件{suffix}"
        ),
        403 => format!("N 网拒绝访问（HTTP 403）：请确认 API Key 有效{suffix}"),
        404 if nxm => "N 网接口返回 404：模组、文件或 nxm 链接已失效".to_owned(),
        404 => "N 网接口返回 404：接口不存在或已失效".to_owned(),
        429 => "N 网接口请求过于频繁（HTTP 429），请稍后再试".to_owned(),
        c => format!("N 网接口请求失败（HTTP {c}）{suffix}"),
    }
}

/// 收尾 N 网 API 响应：拆分 HTTP 状态、区分连接失败与业务错误文案。
fn finish_api_response(
    stdout: &str,
    stderr: &str,
    label: &str,
    nxm: bool,
) -> Result<String, String> {
    let (body, code) = split_curl_status(stdout);
    if code == 0 {
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("无法连接 {label}（请检查网络或代理设置）")
        } else {
            format!("无法连接 {label}：{detail}")
        });
    }
    if (200..300).contains(&code) {
        return Ok(body);
    }
    let hint = parse_json(&body)
        .ok()
        .and_then(|v| json_error_message(&v))
        .unwrap_or_else(|| body.trim().chars().take(200).collect());
    Err(nexus_http_error(code, &hint, nxm))
}

fn curl_api_get(url: &str, api_key: &str) -> Result<String, String> {
    curl_api_get_with(url, api_key, true)
}

fn curl_api_get_with(url: &str, api_key: &str, nxm: bool) -> Result<String, String> {
    if let Some(bad) = url.chars().find(|c| c.is_control() || *c == '"' || *c == '\\') {
        return Err(format!("请求地址包含非法字符：{bad:?}"));
    }
    let mut cmd = hidden_command(curl_program());
    apply_network_args(&mut cmd);
    cmd.args([
        "-sS",
        "-L",
        "--max-time",
        "60",
        "--connect-timeout",
        "15",
        "-A",
        APP_USER_AGENT,
        "-H",
        "Accept: application/json",
        "-H",
        "Application-Name: MOSSC",
        "-H",
        &format!("Application-Version: {}", env!("CARGO_PKG_VERSION")),
        "-H",
    ]);
    cmd.arg(format!("apikey: {api_key}"));
    cmd.args(["-w", "\n__MOSSC_HTTP__%{http_code}", "--", url]);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = cmd
        .output()
        .map_err(|e| format!("无法调用系统 curl 访问 N 网：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    finish_api_response(&stdout, &stderr, "N 网 API", nxm)
}

/// 发送 GraphQL JSON POST 请求（经 curl 标准输入传递响应体，避免命令行长度与引号问题）。
fn curl_api_post_json(url: &str, api_key: &str, body: &str) -> Result<String, String> {
    if api_key.chars().any(|c| c == '\r' || c == '\n') {
        return Err("N 网 API Key 含有非法换行字符".into());
    }
    let mut cmd = hidden_command(curl_program());
    apply_network_args(&mut cmd);
    cmd.args([
        "-sS",
        "-L",
        "--max-time",
        "60",
        "--connect-timeout",
        "15",
        "-A",
        APP_USER_AGENT,
        "-X",
        "POST",
        "-H",
        "Accept: application/json",
        "-H",
        "Content-Type: application/json",
        "-H",
        "Application-Name: MOSSC",
        "-H",
        &format!("Application-Version: {}", env!("CARGO_PKG_VERSION")),
        "-H",
        "Protocol-Version: 1.0.0",
        "-H",
        &format!("apikey: {api_key}"),
        "--data-binary",
        "@-",
        "-w",
        "\n__MOSSC_HTTP__%{http_code}",
        "--",
        url,
    ]);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法调用系统 curl 访问 N 网 GraphQL：{e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body.as_bytes());
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("等待 N 网 GraphQL 请求结束失败：{e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    finish_api_response(&stdout, &stderr, "N 网 GraphQL API", false)
}

/// 轻量检测 N 网 API 连接与 API Key 是否有效（GET /users/validate.json）。
pub fn check_nexus_api_connection(api_key: &str) -> Result<(), String> {
    let url = format!("{API_BASE}/users/validate.json");
    curl_api_get_with(&url, api_key, false).map(|_| ())
}

// ───────────────────────── CDN 探测 ─────────────────────────

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProbeInfo {
    pub status: Option<u16>,
    pub total: Option<u64>,
    pub accepts_ranges: bool,
}

/// 解析 curl 输出的响应头（可能包含重定向的多个响应块，以最后一个为准）。
pub fn parse_probe_headers(text: &str) -> ProbeInfo {
    let mut info = ProbeInfo::default();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        if line.to_ascii_uppercase().starts_with("HTTP/") {
            let status = line
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u16>().ok());
            info = ProbeInfo {
                status,
                total: None,
                accepts_ranges: false,
            };
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let value = v.trim();
        match key.as_str() {
            "content-length" => {
                if let Ok(n) = value.parse::<u64>() {
                    // 301/302 的响应体长度不代表文件大小，仅在最终 200/206 响应采用；
                    // 但若解析器只拿到一段无状态行的头，也接受 content-length。
                    if matches!(info.status, None | Some(200)) {
                        info.total = Some(n);
                    }
                }
            }
            "accept-ranges" => {
                if value.to_ascii_lowercase().contains("bytes") {
                    info.accepts_ranges = true;
                }
            }
            "content-range" => {
                if let Some((_, total_part)) = value.rsplit_once('/') {
                    if let Ok(n) = total_part.trim().parse::<u64>() {
                        if n > 0 {
                            info.total = Some(n);
                        }
                    }
                }
                info.accepts_ranges = true;
            }
            _ => {}
        }
        if info.status == Some(206) {
            info.accepts_ranges = true;
        }
    }
    info
}

/// 探测单条 CDN 链路的 Range 能力与总大小（Range 0-0 请求，避免 HEAD 不声明
/// `Accept-Ranges` 时误判成单连接；`--max-filesize` 防止服务端忽略 Range 时下载整文件）。
fn probe_link(url: &str) -> (ProbeInfo, f64) {
    let started = Instant::now();
    let null_out = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut cmd = hidden_command(curl_program());
    apply_network_args(&mut cmd);
    let out = cmd
        .args([
            "-sS",
            "-L",
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "--max-filesize",
            "1024",
            "-A",
            APP_USER_AGENT,
            "-r",
            "0-0",
            "-D",
            "-",
            "-o",
            null_out,
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    if let Ok(out) = out {
        if !out.stdout.is_empty() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut info = parse_probe_headers(&text);
            // Range 探测收到 200 说明服务端忽略了 Range，不能按多线程分片处理。
            if info.status == Some(200) {
                info.accepts_ranges = false;
            }
            if info.status.is_some() || info.total.is_some() || info.accepts_ranges {
                return (info, started.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
    // Range 请求被拒且没拿到任何响应时，尝试 HEAD 兜底获取文件大小（仍不视为支持 Range）。
    let mut head_cmd = hidden_command(curl_program());
    apply_network_args(&mut head_cmd);
    let head = head_cmd
        .args([
            "-sS",
            "-L",
            "-I",
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "-A",
            APP_USER_AGENT,
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    if let Ok(out) = head {
        if !out.stdout.is_empty() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut info = parse_probe_headers(&text);
            if info.status == Some(200) {
                info.accepts_ranges = false;
            }
            return (info, started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    (ProbeInfo::default(), started.elapsed().as_secs_f64() * 1000.0)
}

/// 从并发探测结果中选出主链路：优先真正支持 Range，其次拿到文件大小，再选响应最快。
fn choose_primary_probe(results: &[(usize, ProbeInfo, f64)]) -> Option<usize> {
    let score = |p: &ProbeInfo| (!p.accepts_ranges, p.total.is_none());
    results
        .iter()
        .filter(|(_, p, _)| p.accepts_ranges || p.total.is_some())
        .min_by(|a, b| {
            score(&a.1)
                .cmp(&score(&b.1))
                .then_with(|| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
        })
        .map(|(idx, _, _)| *idx)
        .or_else(|| {
            results
                .iter()
                .filter(|(_, p, _)| p.status.is_some_and(|s| (200..400).contains(&s)))
                .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(idx, _, _)| *idx)
        })
        .or_else(|| results.first().map(|(idx, _, _)| *idx))
}

/// 并发探测所有可用 CDN 链路并返回主链路下标与探测信息。
fn select_primary_link(urls: &[String]) -> (usize, ProbeInfo) {
    let Some(first) = urls.first() else {
        return (0, ProbeInfo::default());
    };
    if urls.len() == 1 {
        let (info, _) = probe_link(first);
        return (0, info);
    }
    let (tx, rx) = mpsc::channel::<(usize, ProbeInfo, f64)>();
    let mut probed = 0usize;
    for (idx, url) in urls.iter().enumerate().take(8) {
        let url = url.clone();
        let tx = tx.clone();
        if thread::Builder::new()
            .name(format!("mossc-probe-{idx}"))
            .spawn(move || {
                let (info, ms) = probe_link(&url);
                let _ = tx.send((idx, info, ms));
            })
            .is_ok()
        {
            probed += 1;
        }
    }
    drop(tx);
    let deadline = Instant::now() + Duration::from_secs(17);
    let mut results: Vec<(usize, ProbeInfo, f64)> = Vec::new();
    while results.len() < probed {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match rx.recv_timeout(deadline - now) {
            Ok(item) => results.push(item),
            Err(_) => break,
        }
    }
    let Some(index) = choose_primary_probe(&results) else {
        return (0, ProbeInfo::default());
    };
    let info = results
        .iter()
        .find(|(idx, _, _)| *idx == index)
        .map(|(_, info, _)| *info)
        .unwrap_or_default();
    (index, info)
}

// ───────────────────────── 轻量 JSON 解析 ─────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(map) => map.get(key),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&Vec<JsonValue>> {
        match self {
            JsonValue::Array(items) => Some(items),
            _ => None,
        }
    }
}

pub fn parse_json(input: &str) -> Result<JsonValue, String> {
    let mut parser = JsonParser {
        chars: input.chars().collect(),
        pos: 0,
    };
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos < parser.chars.len() {
        return Err("JSON 末尾存在多余内容".into());
    }
    Ok(value)
}

struct JsonParser {
    chars: Vec<char>,
    pos: usize,
}

impl JsonParser {
    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }
    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_object(),
            Some('[') => self.parse_array(),
            Some('"') => Ok(JsonValue::Str(self.parse_string()?)),
            Some('t') => {
                self.expect_word("true")?;
                Ok(JsonValue::Bool(true))
            }
            Some('f') => {
                self.expect_word("false")?;
                Ok(JsonValue::Bool(false))
            }
            Some('n') => {
                self.expect_word("null")?;
                Ok(JsonValue::Null)
            }
            Some(c) if c == '-' || c.is_ascii_digit() => self.parse_number(),
            Some(c) => Err(format!("JSON 出现意外字符“{c}”")),
            None => Err("JSON 提前结束".into()),
        }
    }
    fn expect_word(&mut self, word: &str) -> Result<(), String> {
        for expected in word.chars() {
            match self.next() {
                Some(c) if c == expected => {}
                _ => return Err(format!("JSON 期望 {word}")),
            }
        }
        Ok(())
    }
    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.next(); // {
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some('"') {
                return Err("JSON 对象键必须是字符串".into());
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.next() != Some(':') {
                return Err("JSON 对象键后缺少 :".into());
            }
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.next() {
                Some(',') => continue,
                Some('}') => break,
                _ => return Err("JSON 对象缺少 , 或 }".into()),
            }
        }
        Ok(JsonValue::Object(map))
    }
    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.next(); // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.next() {
                Some(',') => continue,
                Some(']') => break,
                _ => return Err("JSON 数组缺少 , 或 ]".into()),
            }
        }
        Ok(JsonValue::Array(items))
    }
    fn parse_string(&mut self) -> Result<String, String> {
        if self.next() != Some('"') {
            return Err("JSON 字符串缺少引号".into());
        }
        let mut out = String::new();
        while let Some(c) = self.next() {
            match c {
                '"' => return Ok(out),
                '\\' => match self.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('b') => out.push('\u{0008}'),
                    Some('f') => out.push('\u{000C}'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('u') => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            // 代理对：期望后续 \uXXXX
                            if self.peek() == Some('\\') {
                                self.pos += 1;
                                if self.next() != Some('u') {
                                    return Err("JSON 代理对格式错误".into());
                                }
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("JSON 代理对低位无效".into());
                                }
                                let cp = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                out.push(char::from_u32(cp).ok_or("JSON Unicode 码点无效")?);
                            } else {
                                return Err("JSON 代理对不完整".into());
                            }
                        } else {
                            out.push(char::from_u32(code as u32).ok_or("JSON Unicode 码点无效")?);
                        }
                    }
                    _ => return Err("JSON 字符串转义无效".into()),
                },
                c if (c as u32) < 0x20 => return Err("JSON 字符串包含控制字符".into()),
                c => out.push(c),
            }
        }
        Err("JSON 字符串未闭合".into())
    }
    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut v = 0u16;
        for _ in 0..4 {
            let c = self.next().ok_or("JSON Unicode 转义不完整")?;
            let d = c.to_digit(16).ok_or("JSON Unicode 转义含非十六进制字符")? as u16;
            v = (v << 4) | d;
        }
        Ok(v)
    }
    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let raw: String = self.chars[start..self.pos].iter().collect();
        raw.parse::<f64>()
            .map(JsonValue::Number)
            .map_err(|_| format!("JSON 数字无效：{raw}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_parser_handles_arrays_escapes_and_unicode() {
        let v = parse_json(
            r#"{"name":"测试 \"模组\" \u4e2d\u6587","list":[{"url":"https://a.example/1.zip","n":1},{"url":"https://b.example/2.zip"}],"ok":true}"#,
        )
        .unwrap();
        assert_eq!(v.get("name").and_then(JsonValue::as_str), Some("测试 \"模组\" 中文"));
        let arr = match v.get("list").unwrap() {
            JsonValue::Array(a) => a,
            _ => panic!("list 应为数组"),
        };
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0].get("url").and_then(JsonValue::as_str), Some("https://a.example/1.zip"));
        assert!(parse_json("{bad}").is_err());
    }

    #[test]
    fn download_links_parser_filters_and_reports_errors() {
        let links = parse_download_links(
            r#"[{"name":"CDN 1","short_name":"cdn1","url":"https://cf.example/a.zip"},{"name":"bad","url":"ftp://x/a.zip"},{"name":"CDN 2","url":"http://b.example/a.zip"}]"#,
        )
        .unwrap();
        assert_eq!(links.len(), 2);
        assert!(links[0].url.starts_with("https://cf.example"));
        assert_eq!(links[1].name.as_deref(), Some("CDN 2"));
        let err = parse_download_links(r#"{"error":"Not premium"}"#).unwrap_err();
        assert!(err.contains("Not premium"));
        assert!(parse_download_links("[]").unwrap().is_empty());
    }

    #[test]
    fn download_links_parser_accepts_nexus_v1_uppercase_uri_and_v3_nested_links() {
        // N 网 v1 download_link.json 实际返回大写 URI 字段。
        let v1 = r#"[{"name":"Nexus CDN","short_name":"nexus-cdn","URI":"https://files.nexus-cdn.com/123/Mod.zip"},{"name":"Backup","short_name":"backup","URI":"https://supporter-files.nexus-cdn.com/123/Mod.zip"}]"#;
        let links = parse_download_links(v1).unwrap();
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].name.as_deref(), Some("Nexus CDN"));
        assert!(links[0].url.contains("files.nexus-cdn.com"));
        assert!(links[1].url.contains("supporter-files.nexus-cdn.com"));
        // v3 文档格式：data.links[].url
        let v3 = r#"{"data":{"links":[{"name":"CDN","short_name":"cdn","url":"https://cdn.example/f.zip"}],"expires_at":"2030-01-01T00:00:00Z"}}"#;
        let links3 = parse_download_links(v3).unwrap();
        assert_eq!(links3.len(), 1);
        assert_eq!(links3[0].url, "https://cdn.example/f.zip");
    }

    #[test]
    fn probe_headers_track_last_response_and_content_range() {
        let head = "HTTP/1.1 302 Found\r\nContent-Length: 12\r\nLocation: https://cdn/a\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nAccept-Ranges: bytes\r\n\r\n";
        let info = parse_probe_headers(head);
        assert_eq!(info.status, Some(200));
        assert_eq!(info.total, Some(1048576));
        assert!(info.accepts_ranges);
        let ranged = "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-0/9876543\r\nContent-Length: 1\r\n";
        let info = parse_probe_headers(ranged);
        assert_eq!(info.total, Some(9876543));
        assert!(info.accepts_ranges);
        assert_eq!(decide_parts(Some(9876543), true), 6);
        assert_eq!(decide_parts(Some(1024), true), 1);
        assert_eq!(decide_parts(Some(99999999), false), 1);
    }

    #[test]
    fn proxy_server_normalization_supports_plain_and_protocol_specific_forms() {
        assert_eq!(
            normalize_proxy_server(" 127.0.0.1:7897 ").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7897;socks=127.0.0.1:7898")
                .as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            normalize_proxy_server("socks=127.0.0.1:1080").as_deref(),
            Some("socks5h://127.0.0.1:1080")
        );
        assert_eq!(
            normalize_proxy_server("socks://127.0.0.1:1080").as_deref(),
            Some("socks5h://127.0.0.1:1080")
        );
        assert_eq!(normalize_proxy_server("  "), None);
    }

    #[test]
    fn primary_link_prefers_fastest_ranged_cdn() {
        let ranged = ProbeInfo {
            status: Some(206),
            total: Some(100),
            accepts_ranges: true,
        };
        let full = ProbeInfo {
            status: Some(200),
            total: Some(100),
            accepts_ranges: false,
        };
        let results = vec![
            (0, full, 5.0),
            (1, ranged, 80.0),
            (2, ranged, 20.0),
        ];
        assert_eq!(choose_primary_probe(&results), Some(2));
    }

    #[test]
    fn queued_download_options_split_rate_and_retry_rounds() {
        let unlimited = DownloadOptions {
            speed_limit_kbps: 0,
            retry_count: 3,
        };
        assert_eq!(unlimited.per_connection_limit(4), None);
        assert_eq!(unlimited.attempts_for(2), 6);
        let limited = DownloadOptions {
            speed_limit_kbps: 1000,
            retry_count: 1,
        };
        assert_eq!(limited.per_connection_limit(1), Some(1000));
        assert_eq!(limited.per_connection_limit(4), Some(250));
        assert_eq!(limited.per_connection_limit(16), Some(62));
        let tiny = DownloadOptions {
            speed_limit_kbps: 2,
            retry_count: 0,
        };
        assert_eq!(tiny.per_connection_limit(8), Some(1));
        assert_eq!(tiny.attempts_for(0), 1);
    }

    #[test]
    fn filename_sanitize_and_unique_destination() {
        assert_eq!(sanitize_download_file_name("../../evil\\pack.zip", 1, 2), "pack.zip");
        assert_eq!(sanitize_download_file_name("bad:name?.zip", 1, 2), "badname.zip");
        assert_eq!(sanitize_download_file_name("   ", 12, 34), "mod_12_34.zip");
        assert_eq!(sanitize_download_file_name("CON.zip", 1, 2), "_CON.zip");
        let dir = std::env::temp_dir().join(format!("mossc-dlname-{}", std::process::id()));
        let _ = mossc_vfs::remove_tree_fast(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p1 = unique_destination(&dir, "Mod.zip");
        assert_eq!(p1.file_name().unwrap().to_string_lossy(), "Mod.zip");
        fs::write(&p1, b"x").unwrap();
        let p2 = unique_destination(&dir, "Mod.zip");
        assert_eq!(p2.file_name().unwrap().to_string_lossy(), "Mod (2).zip");
        let _ = mossc_vfs::remove_tree_fast(&dir);
    }

    #[test]
    fn graphql_batch_body_pairs_mod_and_game_with_or_branches() {
        let body = graphql_mods_body(1358, &[101, 202]);
        assert!(body.contains("\"op\":\"OR\""), "{body}");
        assert!(body.contains("\"modId\":[{\"value\":\"101\",\"op\":\"EQUALS\"}]"), "{body}");
        assert!(body.contains("\"gameId\":[{\"value\":\"1358\",\"op\":\"EQUALS\"}]"), "{body}");
        assert!(body.contains("\"count\":2"), "{body}");
        assert!(body.contains("mods(filter: $filter, count: $count)"), "{body}");
    }

    #[test]
    fn graphql_mods_parser_reads_nodes_and_surfaces_errors() {
        let ok = r#"{"data":{"mods":{"nodes":[
            {"modId":123,"name":"Test Mod","version":"2.1.0","author":"Alice"},
            {"modId":"456","name":"Second","version":"1.0","uploader":{"name":"Bob"}}
        ]}}}"#;
        let parsed = parse_graphql_mod_nodes(ok).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, 123);
        assert_eq!(parsed[0].1.version.as_deref(), Some("2.1.0"));
        assert_eq!(parsed[0].1.author.as_deref(), Some("Alice"));
        assert_eq!(parsed[1].0, 456);
        assert_eq!(parsed[1].1.author.as_deref(), Some("Bob"));
        let err = parse_graphql_mod_nodes(r#"{"errors":[{"message":"quota exceeded"}]}"#).unwrap_err();
        assert!(err.contains("quota exceeded"));
        assert!(parse_graphql_mod_nodes(r#"{"data":{}}"#).is_err());
    }

    #[test]
    fn downloaded_archives_are_validated_before_acceptance() {
        let dir = std::env::temp_dir().join(format!("mossc-dlvalidate-{}", std::process::id()));
        let _ = mossc_vfs::remove_tree_fast(&dir);
        fs::create_dir_all(&dir).unwrap();
        let bad_zip = dir.join("bad.zip");
        fs::write(&bad_zip, b"not a zip archive").unwrap();
        assert!(validate_downloaded_archive(&bad_zip, "bad.zip").is_err());
        let bad_7z = dir.join("bad.7z");
        fs::write(&bad_7z, b"not a 7z archive").unwrap();
        assert!(validate_downloaded_archive(&bad_7z, "bad.7z").is_err());
        let bad_rar = dir.join("bad.rar");
        fs::write(&bad_rar, b"not rar").unwrap();
        assert!(validate_downloaded_archive(&bad_rar, "bad.rar").is_err());
        let good_rar = dir.join("good.rar");
        fs::write(&good_rar, b"Rar!\x1a\x07\x00rest").unwrap();
        assert!(validate_downloaded_archive(&good_rar, "good.rar").is_ok());
        let plain = dir.join("tool.exe");
        fs::write(&plain, b"MZ").unwrap();
        assert!(validate_downloaded_archive(&plain, "tool.exe").is_ok());
        let _ = mossc_vfs::remove_tree_fast(&dir);
    }
}