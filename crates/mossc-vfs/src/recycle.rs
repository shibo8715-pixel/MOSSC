//! 回收站操作：把文件或目录移入系统回收站。
//!
//! 两条路径：
//! 1. **本地 NTFS 快速路径**（与文件管理器常用做法一致）：对本地固定盘、非重解析点/云占位、
//!    回收站目录已存在且容量允许的顶层项目，直接写入该卷回收站的 `$I` 记录（版本 2）并把
//!    项目改名到同卷 `$R` 名称，避免系统 Shell 引擎逐文件扫描；任何前提不满足或改名失败时
//!    自动回退第 2 条；
//! 2. **Windows Shell 回退**：`SHFileOperationW(FO_DELETE, FOF_ALLOWUNDO)`，行为与原先一致。
//!
//! `mossc-vfs` 是工作区唯一允许 unsafe 的 crate，业务层只调用本模块的安全封装。

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use crate::fastfs;

#[cfg(windows)]
#[repr(C)]
struct ShFileOpStructW {
    hwnd: *mut c_void,
    w_func: u32,
    p_from: *const u16,
    p_to: *const u16,
    f_flags: u16,
    f_any_operations_aborted: i32,
    h_name_mappings: *mut c_void,
    lpsz_progress_title: *const u16,
}

#[cfg(windows)]
#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(windows)]
const FOLDERID_RECYCLE_BIN_FOLDER: Guid = Guid {
    data1: 0xB7534046,
    data2: 0x3ECB,
    data3: 0x4C18,
    data4: [0xBE, 0x4E, 0x64, 0xCD, 0x4C, 0xB7, 0xD6, 0xAC],
};

#[cfg(windows)]
#[repr(C)]
struct ShQueryRbInfo {
    cb_size: u32,
    size: i64,
    num_items: i64,
}

#[cfg(windows)]
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    fn SHGetKnownFolderPath(
        rfid: *const Guid,
        dw_flags: u32,
        h_token: *mut c_void,
        ppsz_path: *mut *mut u16,
    ) -> i32;
    fn SHQueryRecycleBinW(
        psz_root_path: *const u16,
        p_sh_query_rb_info: *mut ShQueryRbInfo,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(pv: *mut c_void);
}

#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        hkey: isize,
        lp_sub_key: *const u16,
        lp_value: *const u16,
        dw_flags: u32,
        pdw_type: *mut u32,
        pv_data: *mut c_void,
        pcb_data: *mut u32,
    ) -> i32;
}

#[cfg(windows)]
const HKEY_CURRENT_USER: isize = 0x80000001u32 as i32 as isize;
#[cfg(windows)]
const HKEY_LOCAL_MACHINE: isize = 0x80000002u32 as i32 as isize;
#[cfg(windows)]
const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
/// `$I` 记录版本（与 Windows 10/11 回收站记录一致）。
pub const RECORD_VERSION: i64 = 2;
/// 回收站默认上限占卷容量比例（5%）。
const DEFAULT_BIN_FRACTION: u64 = 20;
/// `$I` 记录中每个条目的最大原路径长度（UTF-16 单元），防止异常数据。
const MAX_PATH_UTF16: usize = 32_768;

/// 把单个路径移入系统回收站。
pub fn recycle_path(path: &Path) -> Result<(), String> {
    recycle_paths(std::slice::from_ref(&path.to_path_buf()))
}

/// 把多个路径一次性移入系统回收站（可撤销，由系统回收站接管）。
///
/// 逐个尝试本地 NTFS 快速路径；未命中或失败的项目合并后交给 Shell 引擎回退，
/// 最终结果与原先 `SHFileOperationW` 一致（回退部分失败时返回错误）。
pub fn recycle_paths(paths: &[PathBuf]) -> Result<(), String> {
    #[cfg(windows)]
    {
        if paths.is_empty() {
            return Ok(());
        }
        let mut leftovers: Vec<PathBuf> = Vec::new();
        for path in paths {
            if path.parent().is_none() {
                return Err(format!("拒绝移入回收站：不能操作磁盘根目录 {}", path.display()));
            }
            if fast_recycle_one(path).is_err() {
                leftovers.push(path.clone());
            }
        }
        if leftovers.is_empty() {
            return Ok(());
        }
        recycle_with_shell(&leftovers)
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err("当前平台不支持系统回收站".into())
    }
}

/// 构造 `$I` 记录（版本 2）：version(8) + size(8) + FILETIME(8) + 路径字符数(4) + UTF-16 路径（含 NUL）。
/// 纯函数，便于单元测试核对布局。
pub fn build_recycle_record(original_path: &Path, size: u64, deletion_filetime: i64) -> Vec<u8> {
    let mut units: Vec<u16> = original_path
        .to_string_lossy()
        .encode_utf16()
        .take(MAX_PATH_UTF16 - 1)
        .collect();
    units.push(0);
    let mut out = Vec::with_capacity(28 + units.len() * 2);
    out.extend_from_slice(&RECORD_VERSION.to_le_bytes());
    out.extend_from_slice(&(size as i64).to_le_bytes());
    out.extend_from_slice(&deletion_filetime.to_le_bytes());
    out.extend_from_slice(&(units.len() as u32).to_le_bytes());
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

/// 当前时间换算为 Windows FILETIME（100ns since 1601-01-01）。
fn now_filetime() -> i64 {
    const WINDOWS_EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let since_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (since_unix.as_secs() as i64 + WINDOWS_EPOCH_DIFF_SECS)
        .saturating_mul(10_000_000)
        .saturating_add((since_unix.subsec_nanos() / 100) as i64)
}

/// 快速路径的单条结果：`Ok(())` 已将项目写入回收站；`Err(())` 表示不适用/失败，应回退 Shell。
fn fast_recycle_one(path: &Path) -> Result<(), ()> {
    #[cfg(windows)]
    {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().ok().map(|c| c.join(path)).ok_or(())?
        };
        if absolute.parent().is_none() {
            return Err(());
        }
        let volume_root = fastfs::local_volume_root(&absolute).ok_or(())?;
        // 组策略关闭回收站或触发永久删除时一律回退 Shell。
        if policy_disables_recycle() {
            return Err(());
        }
        let attrs = fastfs::path_attributes(&absolute).ok_or(())?;
        let (is_dir, size) = measure_recyclable(&absolute, attrs)?;
        let bin = user_bin_for_volume(&volume_root)?;
        ensure_bin_capacity(&volume_root, &bin, size)?;
        let file_name = absolute.file_name().and_then(|n| n.to_str()).ok_or(())?;
        let ext = extension_with_dot(file_name);
        let record = build_recycle_record(&absolute, size, now_filetime());
        let (record_path, data_path) = allocate_recycle_names(&bin, &ext)?;
        // 先写 $I 记录（create_new 防覆盖已有回收站条目）。
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&record_path)
                .map_err(|_| ())?;
            f.write_all(&record).map_err(|_| ())?;
            f.flush().map_err(|_| ())?;
        }
        // 把项目改名到同卷 $R 名称（无替换）；失败清理 $I 并回退。
        if move_into_bin(&absolute, &data_path).is_err() {
            let _ = std::fs::remove_file(&record_path);
            return Err(());
        }
        let _ = is_dir;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(())
    }
}

/// 原文件名扩展名（含点）；无扩展名或目录返回空串。
fn extension_with_dot(name: &str) -> String {
    match name.rfind('.') {
        Some(pos) if pos > 0 && pos + 1 < name.len() => name[pos..].to_string(),
        _ => String::new(),
    }
}

#[cfg(windows)]
fn policy_disables_recycle() -> bool {
    fn value_is_one(hkey: isize, sub: &str) -> bool {
        let sub_w: Vec<u16> = sub.encode_utf16().chain(std::iter::once(0)).collect();
        let val_w: Vec<u16> = "NoRecycleFiles".encode_utf16().chain(std::iter::once(0)).collect();
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = 0u32;
        // SAFETY: 宽字符串 NUL 结尾，输出缓冲区大小匹配。
        let code = unsafe {
            RegGetValueW(
                hkey,
                sub_w.as_ptr(),
                val_w.as_ptr(),
                RRF_RT_REG_DWORD,
                &mut kind,
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            )
        };
        code == 0 && data != 0
    }
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    value_is_one(HKEY_CURRENT_USER, PATH) || value_is_one(HKEY_LOCAL_MACHINE, PATH)
}

/// 当前用户回收站目录（来自系统已知文件夹；失败返回 `Err` 回退 Shell）。
#[cfg(windows)]
fn current_user_recycle_dir() -> Result<PathBuf, ()> {
    use std::os::windows::ffi::OsStringExt;
    let mut ptr: *mut u16 = std::ptr::null_mut();
    // SAFETY: 已知文件夹 CLSID 合法；输出指针由系统分配，随后用 CoTaskMemFree 释放。
    let hr = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_RECYCLE_BIN_FOLDER,
            0,
            std::ptr::null_mut(),
            &mut ptr,
        )
    };
    if hr < 0 || ptr.is_null() {
        return Err(());
    }
    let mut len = 0usize;
    // SAFETY: ptr 为系统返回的 NUL 结尾宽字符串。
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        let path = PathBuf::from(std::ffi::OsString::from_wide(slice));
        CoTaskMemFree(ptr as *mut c_void);
        Ok(path)
    }
}

/// 取当前用户 SID（从已知回收站目录的末级名称得到），拼出目标卷上的用户回收站目录。
#[cfg(windows)]
fn user_bin_for_volume(volume_root: &Path) -> Result<PathBuf, ()> {
    let known = current_user_recycle_dir()?;
    let sid = known.file_name().and_then(|n| n.to_str()).ok_or(())?;
    if !sid.starts_with("S-") {
        return Err(());
    }
    let bin = volume_root.join("$Recycle.Bin").join(sid);
    let meta = std::fs::symlink_metadata(&bin).map_err(|_| ())?;
    if !meta.is_dir() {
        return Err(());
    }
    if fastfs::path_attributes(&bin).is_some_and(fastfs::is_reparse_attributes) {
        return Err(());
    }
    Ok(bin)
}

/// 项目是否可走快速路径：非重解析点/云占位，且子树内也没有；返回（是否目录, 字节数）。
fn measure_recyclable(path: &Path, root_attrs: u32) -> Result<(bool, u64), ()> {
    if fastfs::is_reparse_attributes(root_attrs) || fastfs::is_cloud_attributes(root_attrs) {
        return Err(());
    }
    let is_dir = root_attrs & 0x10 != 0;
    if !is_dir {
        let md = std::fs::symlink_metadata(path).map_err(|_| ())?;
        return Ok((false, md.len()));
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let entries = fastfs::list_dir_fast(&cur).map_err(|_| ())?;
        for entry in entries {
            if entry.is_reparse
                || fastfs::is_reparse_attributes(entry.attributes)
                || fastfs::is_cloud_attributes(entry.attributes)
            {
                return Err(());
            }
            if entry.is_dir {
                stack.push(cur.join(&entry.name));
            } else {
                total = total.saturating_add(entry.size);
            }
        }
    }
    Ok((true, total))
}

/// 回收站容量检查：当前占用 + 本项目大小不得超过该卷回收站上限。
/// 上限读取注册表 MaxCapacity（MB）；缺失时按卷容量 5% 计算。查询失败则回退 Shell。
#[cfg(windows)]
fn ensure_bin_capacity(volume_root: &Path, bin: &Path, item_size: u64) -> Result<(), ()> {
    let _ = bin;
    let root_w: Vec<u16> = volume_root
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut info = ShQueryRbInfo {
        cb_size: std::mem::size_of::<ShQueryRbInfo>() as u32,
        size: 0,
        num_items: 0,
    };
    // SAFETY: root_w 为 NUL 结尾宽字符串，info 已按结构大小初始化。
    let hr = unsafe { SHQueryRecycleBinW(root_w.as_ptr(), &mut info) };
    if hr < 0 || info.size < 0 {
        return Err(());
    }
    let max_bytes = bin_max_bytes(volume_root).ok_or(())?;
    let used = info.size as u64;
    if used.saturating_add(item_size) > max_bytes {
        return Err(());
    }
    Ok(())
}

#[cfg(windows)]
fn bin_max_bytes(volume_root: &Path) -> Option<u64> {
    fn read_dword(hkey: isize, sub: &str, name: &str) -> Option<u32> {
        let sub_w: Vec<u16> = sub.encode_utf16().chain(std::iter::once(0)).collect();
        let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = 0u32;
        // SAFETY: 宽字符串 NUL 结尾，输出缓冲区大小匹配。
        let code = unsafe {
            RegGetValueW(
                hkey,
                sub_w.as_ptr(),
                name_w.as_ptr(),
                RRF_RT_REG_DWORD,
                &mut kind,
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            )
        };
        (code == 0).then_some(data)
    }
    // 卷 GUID 形如 \\?\Volume{...}\ → 注册表子键使用 {GUID}。
    let guid = volume_guid(volume_root);
    let mut capacity_mb: Option<u32> = None;
    if let Some(guid) = &guid {
        let sub = format!(
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}"
        );
        capacity_mb = read_dword(HKEY_CURRENT_USER, &sub, "MaxCapacity");
    }
    if capacity_mb.is_none() {
        capacity_mb = read_dword(
            HKEY_CURRENT_USER,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket",
            "MaxCapacity",
        );
    }
    let mb = match capacity_mb {
        Some(0) => return None, // 关闭回收站：回退 Shell
        Some(v) => u64::from(v),
        None => {
            let total = fastfs::volume_total_bytes(volume_root)?;
            (total / DEFAULT_BIN_FRACTION) / (1024 * 1024)
        }
    };
    Some(mb.saturating_mul(1024 * 1024))
}

#[cfg(windows)]
fn volume_guid(volume_root: &Path) -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetVolumeNameForVolumeMountPointW(
            lp_volume_mount_point: *const u16,
            lp_volume_name_buffer: *mut u16,
            n_buffer_length: u32,
        ) -> i32;
    }
    let root_w: Vec<u16> = volume_root
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut buf = vec![0u16; 260];
    // SAFETY: root_w 为 NUL 结尾宽字符串，buf 长度按字符数传入。
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(root_w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    let start = text.find("Volume{")? + "Volume".len();
    let end = text[start..].find('}')? + start + 1;
    Some(text[start..end].to_string())
}

/// 在回收站目录内分配一对未占用的 `$I...` / `$R...` 名称（6 位随机后缀 + 原扩展名）。
#[cfg(windows)]
fn allocate_recycle_names(bin: &Path, ext: &str) -> Result<(PathBuf, PathBuf), ()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    for _ in 0..64 {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64)
            .unwrap_or(0);
        let mut seed = nanos
            .wrapping_mul(6364136223846793005)
            .wrapping_add(seq.wrapping_mul(1442695040888963407))
            .wrapping_add(std::process::id() as u64);
        let mut suffix = String::with_capacity(6);
        for _ in 0..6 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            suffix.push(ALPHABET[(seed as usize) % ALPHABET.len()] as char);
        }
        let record_name = format!("$I{suffix}{ext}");
        let data_name = format!("$R{suffix}{ext}");
        let record = bin.join(&record_name);
        let data = bin.join(&data_name);
        if !record.exists() && !data.exists() {
            return Ok((record, data));
        }
    }
    Err(())
}

/// 把项目改名进入回收站（同卷无替换）。
#[cfg(windows)]
fn move_into_bin(from: &Path, to: &Path) -> Result<(), ()> {
    fastfs::move_no_replace(from, to).map_err(|_| ())
}

/// Windows Shell 回退路径（与原先实现一致）。
#[cfg(windows)]
fn recycle_with_shell(paths: &[PathBuf]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;

    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    if paths.is_empty() {
        return Ok(());
    }
    let mut wide: Vec<u16> = Vec::new();
    for path in paths {
        if path.parent().is_none() {
            return Err(format!("拒绝移入回收站：不能操作磁盘根目录 {}", path.display()));
        }
        let absolute = if path.is_absolute() {
            path.clone()
        } else {
            std::env::current_dir()
                .map_err(|e| format!("无法确定当前目录：{e}"))?
                .join(path)
        };
        wide.extend(absolute.as_os_str().encode_wide());
        wide.push(0);
    }
    wide.push(0);
    let mut op = ShFileOpStructW {
        hwnd: std::ptr::null_mut(),
        w_func: FO_DELETE,
        p_from: wide.as_ptr(),
        p_to: std::ptr::null(),
        f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT,
        f_any_operations_aborted: 0,
        h_name_mappings: std::ptr::null_mut(),
        lpsz_progress_title: std::ptr::null(),
    };
    // SAFETY: wide 为双 NUL 结尾的绝对路径 UTF-16 缓冲；结构体字段按 Win32 布局初始化，
    // 调用期间缓冲与结构体均在栈上保持有效，SHFileOperationW 不保留传入指针。
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("移入系统回收站失败（SHFileOperation 错误码 {code}）"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycle_record_v2_layout_matches_windows() {
        let path = Path::new(r"C:\Games\Skyrim\Data\test mod.esp");
        let rec = build_recycle_record(path, 4096, 0x01D0_0000_0000_0000);
        assert_eq!(&rec[0..8], &2i64.to_le_bytes());
        assert_eq!(&rec[8..16], &4096i64.to_le_bytes());
        assert_eq!(&rec[16..24], &0x01D0_0000_0000_0000i64.to_le_bytes());
        let units = path.to_string_lossy().encode_utf16().count() + 1;
        assert_eq!(&rec[24..28], &(units as u32).to_le_bytes());
        assert_eq!(rec.len(), 28 + units * 2);
        assert_eq!(&rec[rec.len() - 2..], &0u16.to_le_bytes());
    }

    #[test]
    fn extension_keeps_dot_and_ignores_leading_or_trailing_dot() {
        assert_eq!(extension_with_dot("archive.7z"), ".7z");
        assert_eq!(extension_with_dot("README"), "");
        assert_eq!(extension_with_dot(".hidden"), "");
        assert_eq!(extension_with_dot("trailing."), "");
    }
}
