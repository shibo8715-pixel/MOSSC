//! Windows 快速文件层：大块批量目录枚举、并行树遍历与统计、并行复制与删除、
//! 同卷无替换移动。所有 `unsafe` 封装在本 crate，业务层只通过这里的纯安全接口调用。
//!
//! 设计参考文件管理器常见的系统调用收敛方式：
//! - 目录枚举用 `FindFirstFileExW(FindExInfoBasic + FIND_FIRST_EX_LARGE_FETCH)`，一次返回
//!   名称、属性、大小与目录标志，不再对每个条目额外 `metadata`；
//! - 递归遍历/统计用固定线程池按目录队列分发，输出错误按目录收集；
//! - 复制按“先建完整目录树、再并行复制文件”的方式，保留系统 `fs::copy` 的属性与时间语义；
//! - 彻底删除先并行删文件、再按深度逆序删目录，不递归调用，避免深层目录栈溢出；
//! - 同卷移动使用无标志 `MoveFileExW`（目标存在即失败，绝不替换或跨卷复制）。

use std::collections::VecDeque;
use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

/// 单次目录项信息（由一次 `FindFirstFileExW` 返回，无需再 stat）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FastEntry {
    pub name: String,
    pub is_dir: bool,
    pub is_reparse: bool,
    pub size: u64,
    pub attributes: u32,
}

#[cfg(windows)]
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
#[cfg(windows)]
const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x4_0000;
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
const FILE_ATTRIBUTE_PINNED: u32 = 0x8_0000;
const FILE_ATTRIBUTE_UNPINNED: u32 = 0x10_0000;
/// 同步盘占位属性集合（OneDrive 等）。
pub const CLOUD_ATTRIBUTES: u32 = FILE_ATTRIBUTE_OFFLINE
    | FILE_ATTRIBUTE_RECALL_ON_OPEN
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
    | FILE_ATTRIBUTE_PINNED
    | FILE_ATTRIBUTE_UNPINNED;

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct FileTime {
    low: u32,
    high: u32,
}

#[cfg(windows)]
#[repr(C)]
struct Win32FindDataW {
    file_attributes: u32,
    creation_time: FileTime,
    last_access_time: FileTime,
    last_write_time: FileTime,
    file_size_high: u32,
    file_size_low: u32,
    reserved0: u32,
    reserved1: u32,
    file_name: [u16; 260],
    alternate_file_name: [u16; 14],
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindFirstFileExW(
        lp_file_name: *const u16,
        f_info_level_id: i32,
        lp_find_file_data: *mut Win32FindDataW,
        f_search_op: i32,
        lp_search_filter: *mut c_void,
        dw_additional_flags: u32,
    ) -> *mut c_void;
    fn FindNextFileW(h_find_file: *mut c_void, lp_find_file_data: *mut Win32FindDataW) -> i32;
    fn FindClose(h_find_file: *mut c_void) -> i32;
    fn GetFileAttributesW(lp_file_name: *const u16) -> u32;
    fn MoveFileExW(
        lp_existing_file_name: *const u16,
        lp_new_file_name: *const u16,
        dw_flags: u32,
    ) -> i32;
    fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(
        lp_directory_name: *const u16,
        lp_free_bytes_available_to_caller: *mut u64,
        lp_total_number_of_bytes: *mut u64,
        lp_total_number_of_free_bytes: *mut u64,
    ) -> i32;
}

/// 把路径转换为带 `\\?\` 长路径前缀的宽字符串（已是绝对路径时）。
#[cfg(windows)]
pub fn wide_long_path(path: &Path) -> Vec<u16> {
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    let text = String::from_utf16_lossy(&raw);
    let already = text.starts_with(r"\\?\") || text.starts_with(r"\\.\");
    let absolute = text.len() >= 3
        && text.as_bytes()[1] == b':'
        && (text.as_bytes()[2] == b'\\' || text.as_bytes()[2] == b'/');
    let mut out: Vec<u16> = Vec::with_capacity(raw.len() + 8);
    if already || !absolute {
        out.extend(raw.iter().map(|&c| if c == b'/' as u16 { b'\\' as u16 } else { c }));
    } else {
        out.extend(r"\\?\".encode_utf16());
        // 扩展长度路径关闭了 Win32 分隔符归一化，必须把 `/` 统一改为 `\`。
        out.extend(raw.iter().map(|&c| if c == b'/' as u16 { b'\\' as u16 } else { c }));
    }
    out.push(0);
    out
}

#[cfg(not(windows))]
fn wide_long_path(path: &Path) -> Vec<u16> {
    let _ = path;
    Vec::new()
}

/// 读取单个路径的 Win32 文件属性（失败返回 `None`）。
pub fn path_attributes(path: &Path) -> Option<u32> {
    #[cfg(windows)]
    {
        let wide = wide_long_path(path);
        // SAFETY: wide 为 NUL 结尾宽字符串，调用期间保持有效。
        let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            None
        } else {
            Some(attrs)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// 是否为重解析点（符号链接、目录联接、挂载点等）。
pub fn is_reparse_attributes(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// 是否带同步盘/云占位属性。
pub fn is_cloud_attributes(attributes: u32) -> bool {
    attributes & CLOUD_ATTRIBUTES != 0
}

/// 快速列出单个目录的直接子项（跳过 `.`/`..`，不跟随重解析点；重解析点条目照常返回并带标志）。
pub fn list_dir_fast(dir: &Path) -> io::Result<Vec<FastEntry>> {
    if !dir.is_dir() {
        return match fs::metadata(dir) {
            Ok(md) if md.is_dir() => Ok(Vec::new()),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "路径不是目录",
            )),
            Err(e) => Err(e),
        };
    }
    list_dir_entries(dir)
}

/// 直接枚举已确认存在的目录，不再为每个目录额外做一次 `is_dir` 元数据检查。
#[cfg(windows)]
fn list_dir_entries(dir: &Path) -> io::Result<Vec<FastEntry>> {
    use std::os::windows::ffi::OsStringExt;

    let mut pattern = wide_long_path(dir);
    // 去掉结尾 NUL，补上 \*
    pattern.pop();
    if !pattern.last().is_some_and(|&c| c == b'\\' as u16 || c == b'/' as u16) {
        pattern.push(b'\\' as u16);
    }
    pattern.push(b'*' as u16);
    pattern.push(0);

    let mut data: Win32FindDataW = unsafe { std::mem::zeroed() };
    // FindExInfoBasic = 1，FindExSearchNameMatch = 0，FIND_FIRST_EX_LARGE_FETCH = 2
    // SAFETY: pattern 为 NUL 结尾宽字符串，data 为有效可写结构体。
    let mut handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            1,
            &mut data,
            0,
            std::ptr::null_mut(),
            0x2,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        // 部分文件系统不支持 LARGE_FETCH 时退回普通枚举。
        // SAFETY: 同上。
        handle = unsafe {
            FindFirstFileExW(
                pattern.as_ptr(),
                1,
                &mut data,
                0,
                std::ptr::null_mut(),
                0,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::NotFound {
                return Ok(Vec::new());
            }
            return Err(err);
        }
    }
    let mut out = Vec::new();
    loop {
        let len = data
            .file_name
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.file_name.len());
        let name = std::ffi::OsString::from_wide(&data.file_name[..len])
            .to_string_lossy()
            .into_owned();
        if name != "." && name != ".." && !name.is_empty() {
            let attrs = data.file_attributes;
            out.push(FastEntry {
                name,
                is_dir: attrs & FILE_ATTRIBUTE_DIRECTORY != 0,
                is_reparse: attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0,
                size: (u64::from(data.file_size_high) << 32) | u64::from(data.file_size_low),
                attributes: attrs,
            });
        }
        // SAFETY: handle 由 FindFirstFileExW 返回且尚未关闭；data 有效。
        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            let err = io::Error::last_os_error();
            // SAFETY: 同上，关闭句柄。
            unsafe { FindClose(handle) };
            if err.raw_os_error() == Some(18) {
                // ERROR_NO_MORE_FILES
                break;
            }
            return Err(err);
        }
    }
    Ok(out)
}

#[cfg(not(windows))]
fn list_dir_entries(dir: &Path) -> io::Result<Vec<FastEntry>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let md = entry.metadata()?;
        out.push(FastEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir: md.is_dir(),
            is_reparse: false,
            size: if md.is_file() { md.len() } else { 0 },
            attributes: 0,
        });
    }
    Ok(out)
}
/// 并行遍历使用的线程数：CPU 并行度限制在 2..=8。
pub fn io_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

/// 一次递归遍历的结果。
#[derive(Debug, Default)]
pub struct TreeWalk {
    /// 相对根目录的路径（统一 `/` 分隔，仅文件）。
    pub files: Vec<String>,
    /// 读取目录或目录项失败产生的说明。
    pub warnings: Vec<String>,
    /// 文件总数（与 files.len() 一致，单独保留便于统计）。
    pub file_count: usize,
    /// 文件字节总数。
    pub total_bytes: u64,
}

struct WalkState {
    queue: VecDeque<(PathBuf, String, usize)>,
    active: usize,
    files: Vec<String>,
    warnings: Vec<String>,
    bytes: u64,
    stop: bool,
}

/// 并行递归扫描根目录，返回全部文件相对路径与字节数（默认使用全部 I/O 工作线程）。
///
/// 与既有扫描语义一致：根目录不存在或不是目录时返回空结果并给出警告；跳过重解析点目录
/// （不跟随符号链接/目录联接）；最大深度 64 层。
pub fn walk_tree(root: &Path) -> TreeWalk {
    walk_tree_limited(root, io_threads())
}

/// 使用指定最大工作线程数遍历目录。供同时并行扫描多个模组层时分配并发预算，
/// 避免“层线程 × 层内线程”过度订阅导致磁盘随机读竞争。
pub fn walk_tree_limited(root: &Path, max_workers: usize) -> TreeWalk {
    let mut result = TreeWalk::default();
    if !root.is_dir() {
        result
            .warnings
            .push(format!("目录不存在或不是目录：{}", root.display()));
        return result;
    }
    let state = Arc::new((
        Mutex::new(WalkState {
            queue: VecDeque::from([(root.to_path_buf(), String::new(), 0usize)]),
            active: 0,
            files: Vec::new(),
            warnings: Vec::new(),
            bytes: 0,
            stop: false,
        }),
        Condvar::new(),
    ));
    let workers = max_workers.clamp(1, io_threads());
    if workers <= 1 {
        walk_worker(&state);
    } else {
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let state = Arc::clone(&state);
                scope.spawn(move || walk_worker(&state));
            }
        });
    }
    let (_lock, _cv) = &*state;
    let mut guard = state.0.lock().unwrap();
    result.files = std::mem::take(&mut guard.files);
    result.warnings = std::mem::take(&mut guard.warnings);
    result.total_bytes = guard.bytes;
    guard.stop = true;
    result.file_count = result.files.len();
    result.files.sort();
    result
}

fn walk_worker(state: &Arc<(Mutex<WalkState>, Condvar)>) {
    loop {
        let job = {
            let mut guard = state.0.lock().unwrap();
            loop {
                if let Some(next) = guard.queue.pop_front() {
                    guard.active += 1;
                    break Some(next);
                }
                if guard.active == 0 || guard.stop {
                    break None;
                }
                guard = state.1.wait(guard).unwrap();
            }
        };
        let Some((abs, rel, depth)) = job else {
            return;
        };
        let mut local_files: Vec<(String, u64)> = Vec::new();
        let mut local_dirs: Vec<(PathBuf, String, usize)> = Vec::new();
        let mut local_warnings: Vec<String> = Vec::new();
        match list_dir_entries(&abs) {
            Ok(entries) => {
                for entry in entries {
                    let child_rel = if rel.is_empty() {
                        entry.name.clone()
                    } else {
                        format!("{rel}/{}", entry.name)
                    };
                    if entry.is_reparse {
                        continue;
                    }
                    if entry.is_dir {
                        if depth + 1 < 64 {
                            local_dirs.push((abs.join(&entry.name), child_rel, depth + 1));
                        }
                    } else {
                        local_files.push((child_rel, entry.size));
                    }
                }
            }
            Err(e) => {
                local_warnings.push(format!("无法读取目录 {}：{e}", abs.display()));
            }
        }
        let pushed_dirs = !local_dirs.is_empty();
        let mut guard = state.0.lock().unwrap();
        for (rel_path, size) in local_files {
            guard.bytes = guard.bytes.saturating_add(size);
            guard.files.push(rel_path);
        }
        guard.warnings.extend(local_warnings);
        for dir in local_dirs {
            guard.queue.push_back(dir);
        }
        guard.active -= 1;
        // 有新目录入队时唤醒所有空闲线程并发取任务；全部空闲且队列为空时唤醒退出。
        if pushed_dirs || !guard.queue.is_empty() || guard.active == 0 {
            state.1.notify_all();
        }
    }
}
struct UsageState {
    queue: VecDeque<PathBuf>,
    active: usize,
    files: usize,
    bytes: u64,
    stop: bool,
}

/// 并行统计目录内文件数与总字节数（不额外 stat、不收集路径、不排序）。
pub fn directory_usage_fast(dir: &Path) -> (usize, u64) {
    if !dir.is_dir() {
        return (0, 0);
    }
    let state = Arc::new((
        Mutex::new(UsageState {
            queue: VecDeque::from([dir.to_path_buf()]),
            active: 0,
            files: 0,
            bytes: 0,
            stop: false,
        }),
        Condvar::new(),
    ));
    let workers = io_threads();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let state = Arc::clone(&state);
            scope.spawn(move || usage_worker(&state));
        }
    });
    let (_lock, _cv) = &*state;
    let mut guard = state.0.lock().unwrap();
    guard.stop = true;
    (guard.files, guard.bytes)
}

fn usage_worker(state: &Arc<(Mutex<UsageState>, Condvar)>) {
    loop {
        let job = {
            let mut guard = state.0.lock().unwrap();
            loop {
                if let Some(next) = guard.queue.pop_front() {
                    guard.active += 1;
                    break Some(next);
                }
                if guard.active == 0 || guard.stop {
                    break None;
                }
                guard = state.1.wait(guard).unwrap();
            }
        };
        let Some(abs) = job else {
            return;
        };
        let mut files = 0usize;
        let mut bytes = 0u64;
        let mut subdirs: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = list_dir_entries(&abs) {
            for entry in entries {
                if entry.is_reparse {
                    continue;
                }
                if entry.is_dir {
                    subdirs.push(abs.join(&entry.name));
                } else {
                    files += 1;
                    bytes = bytes.saturating_add(entry.size);
                }
            }
        }
        let pushed_dirs = !subdirs.is_empty();
        let mut guard = state.0.lock().unwrap();
        guard.files = guard.files.saturating_add(files);
        guard.bytes = guard.bytes.saturating_add(bytes);
        for dir in subdirs {
            guard.queue.push_back(dir);
        }
        guard.active -= 1;
        if pushed_dirs || !guard.queue.is_empty() || guard.active == 0 {
            state.1.notify_all();
        }
    }
}
/// 并行复制目录树（目标目录可已存在；同名文件覆盖；拒绝重解析点目录/链接）。
pub fn copy_tree_fast(src: &Path, dst: &Path) -> io::Result<usize> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() || path_attributes(src).is_some_and(is_reparse_attributes) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("不支持复制符号链接：{}", src.display()),
        ));
    }
    if !meta.is_dir() {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dst)?;
        return Ok(1);
    }
    // 收集目录与文件（相对路径）。
    let mut dirs: Vec<String> = vec![String::new()];
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(src.to_path_buf(), String::new())];
    while let Some((cur, rel)) = stack.pop() {
        let entries = list_dir_fast(&cur)?;
        for entry in entries {
            let child_rel = if rel.is_empty() {
                entry.name.clone()
            } else {
                format!("{rel}/{}", entry.name)
            };
            if entry.is_reparse {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("不支持复制符号链接：{}", cur.join(&entry.name).display()),
                ));
            }
            if entry.is_dir {
                dirs.push(child_rel.clone());
                stack.push((cur.join(&entry.name), child_rel));
            } else {
                files.push((child_rel, entry.size));
            }
        }
    }
    fs::create_dir_all(dst)?;
    dirs.sort_by_key(|p| p.matches('/').count());
    for rel in &dirs {
        if rel.is_empty() {
            continue;
        }
        let target = join_rel(dst, rel);
        fs::create_dir_all(&target)?;
    }
    let next = AtomicUsize::new(0);
    let count = AtomicUsize::new(0);
    let failed: Mutex<Option<io::Error>> = Mutex::new(None);
    let stop = AtomicBool::new(false);
    let workers = if files.len() <= 1 { 1 } else { io_threads().min(files.len()) };
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let files = &files;
            let next = &next;
            let count = &count;
            let failed = &failed;
            let stop = &stop;
            scope.spawn(move || loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= files.len() {
                    return;
                }
                let (rel, _) = &files[i];
                let from = join_rel(src, rel);
                let to = join_rel(dst, rel);
                if let Some(parent) = to.parent() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        *failed.lock().unwrap() = Some(e);
                        stop.store(true, Ordering::Relaxed);
                        return;
                    }
                }
                if let Err(e) = fs::copy(&from, &to) {
                    *failed.lock().unwrap() = Some(e);
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
                count.fetch_add(1, Ordering::Relaxed);
            });
        }
        let _ = dirs;
    });
    if let Some(err) = failed.into_inner().unwrap() {        return Err(err);
    }
    Ok(count.load(Ordering::Relaxed))
}

fn join_rel(root: &Path, rel: &str) -> PathBuf {
    if rel.is_empty() {
        return root.to_path_buf();
    }
    let mut out = root.to_path_buf();
    for part in rel.split('/') {
        out.push(part);
    }
    out
}

/// 并行彻底删除目录树（不进入回收站）。删除前按层收集文件与目录，再并行删文件、
/// 按深度逆序删目录；遇只读文件先去掉只读属性再删。路径不存在视为成功。
pub fn remove_tree_fast(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(md) => md,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !meta.is_dir() || path_attributes(path).is_some_and(is_reparse_attributes) {
        remove_one_file(path)?;
        return Ok(());
    }
    let mut files: Vec<PathBuf> = Vec::new();
    let mut dirs: Vec<(usize, PathBuf)> = vec![(0, path.to_path_buf())];
    let mut stack: Vec<(PathBuf, usize)> = vec![(path.to_path_buf(), 0)];
    while let Some((cur, depth)) = stack.pop() {
        let entries = match list_dir_fast(&cur) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for entry in entries {
            let child = cur.join(&entry.name);
            if entry.is_dir {
                if entry.is_reparse {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("拒绝删除目录联接/符号链接：{}", child.display()),
                    ));
                }
                dirs.push((depth + 1, child.clone()));
                stack.push((child, depth + 1));
            } else {
                files.push(child);
            }
        }
    }
    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<io::Error>> = Mutex::new(None);
    let stop = AtomicBool::new(false);
    let workers = if files.len() <= 1 { 1 } else { io_threads().min(files.len()) };
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let files = &files;
            let next = &next;
            let failed = &failed;
            let stop = &stop;
            scope.spawn(move || loop {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= files.len() {
                    return;
                }
                if let Err(e) = remove_one_file(&files[i]) {
                    *failed.lock().unwrap() = Some(e);
                    stop.store(true, Ordering::Relaxed);
                    return;
                }
            });
        }
    });
    if let Some(err) = failed.into_inner().unwrap() {
        return Err(err);
    }
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, dir) in dirs {
        match fs::remove_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn remove_one_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => {
            // 只读文件：去掉只读位再删一次。
            if let Ok(md) = fs::metadata(path) {
                let mut perm = md.permissions();
                if perm.readonly() {
                    perm.set_readonly(false);
                    let _ = fs::set_permissions(path, perm);
                }
            }
            match fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }
        }
    }
}

/// 同卷无替换移动：目标存在（含目录/文件）、跨卷或失败都返回错误（不覆盖、不复制）。
pub fn move_no_replace(src: &Path, dst: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        if dst.exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "目标已存在"));
        }
        let from = wide_long_path(src);
        let to = wide_long_path(dst);
        // SAFETY: 两个宽字符串双 NUL 结尾且调用期间有效；flags=0 不替换、不跨卷复制。
        let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if dst.exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "目标已存在"));
        }
        fs::rename(src, dst)
    }
}

/// 路径所在卷根（如 `C:\`）；非本地盘符路径返回 `None`。
pub fn local_volume_root(path: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    let bytes = text.as_bytes();
    if bytes.len() < 3 || bytes[1] != b':' || bytes[2] != b'\\' && bytes[2] != b'/' {
        return None;
    }
    let root = format!("{}:\\", (bytes[0] as char).to_ascii_uppercase());
    #[cfg(windows)]
    {
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        // GetDriveTypeW: DRIVE_FIXED = 3（只对本地固定盘走快速路径）。
        // SAFETY: wide 为 NUL 结尾宽字符串。
        let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if kind != 3 {
            return None;
        }
    }
    Some(PathBuf::from(root))
}

/// 卷总字节数（失败返回 `None`）。
pub fn volume_total_bytes(root: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        let wide = wide_long_path(root);
        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        // SAFETY: wide 为 NUL 结尾宽字符串；三个出参均有效可写。
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                &mut total,
                &mut total_free,
            )
        };
        if ok == 0 || total == 0 {
            None
        } else {
            Some(total)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = root;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Self {
            let base = std::env::temp_dir().join(format!(
                "mossc-fastfs-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&base).unwrap();
            Self(base)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = remove_tree_fast(&self.0);
        }
    }

    #[test]
    fn list_and_walk_return_relative_paths_and_sizes_without_extra_stat() {
        let s = Scratch::new("walk");
        fs::create_dir_all(s.0.join("a/b")).unwrap();
        fs::write(s.0.join("root.txt"), b"12345").unwrap();
        fs::write(s.0.join("a/b/c.bin"), vec![0u8; 1024]).unwrap();
        let entries = list_dir_fast(&s.0).unwrap();
        assert!(entries.iter().any(|e| e.name == "root.txt" && !e.is_dir && e.size == 5));
        assert!(entries.iter().any(|e| e.name == "a" && e.is_dir));
        let walk = walk_tree(&s.0);
        assert_eq!(walk.files, vec!["a/b/c.bin".to_string(), "root.txt".to_string()]);
        assert_eq!(walk.file_count, 2);
        assert_eq!(walk.total_bytes, 5 + 1024);
        let limited = walk_tree_limited(&s.0, 1);
        assert_eq!(limited.files, walk.files);
        assert_eq!(limited.total_bytes, walk.total_bytes);
        let (count, bytes) = directory_usage_fast(&s.0);
        assert_eq!((count, bytes), (2, 5 + 1024));
        assert!(walk_tree(&s.0.join("missing")).files.is_empty());
    }

    #[test]
    fn copy_tree_fast_parallel_copies_content_and_remove_tree_fast_cleans_up() {
        let s = Scratch::new("copy");
        let src = s.0.join("src");
        let dst = s.0.join("dst");
        for i in 0..16 {
            let dir = src.join(format!("d{}", i % 4));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("f{i}.txt")), format!("payload-{i}")).unwrap();
        }
        let copied = copy_tree_fast(&src, &dst).unwrap();
        assert_eq!(copied, 16);
        for i in 0..16 {
            let p = dst.join(format!("d{}/f{i}.txt", i % 4));
            assert_eq!(fs::read_to_string(&p).unwrap(), format!("payload-{i}"));
        }
        remove_tree_fast(&dst).unwrap();
        assert!(!dst.exists());
    }

    #[test]
    fn move_no_replace_moves_only_into_free_destination() {
        let s = Scratch::new("move");
        let a = s.0.join("a.txt");
        let b = s.0.join("b.txt");
        fs::write(&a, b"a").unwrap();
        move_no_replace(&a, &b).unwrap();
        assert!(!a.exists() && b.exists());
        let c = s.0.join("c.txt");
        fs::write(&c, b"c").unwrap();
        assert!(move_no_replace(&c, &b).is_err());
        assert!(c.exists(), "目标存在时不得覆盖或删除源");
    }

    #[test]
    fn long_path_prefix_is_applied_only_to_absolute_paths() {
        let w = wide_long_path(Path::new(r"C:\Games\x"));
        let text = String::from_utf16_lossy(&w[..w.len() - 1]);
        assert!(text.starts_with(r"\\?\C:\Games\x"));
        let w = wide_long_path(Path::new(r"C:\Games\x"));
        let again = String::from_utf16_lossy(&w[..w.len() - 1]);
        assert_eq!(again.matches(r"\\?\").count(), 1);
    }
}
