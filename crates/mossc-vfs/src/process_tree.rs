//! 进程树跟踪（Toolhelp 快照）：用于让启动监视线程等待“顶层启动器 + 其子进程”。
//!
//! 典型场景：SKSE 的 `skse64_loader.exe` 启动 `SkyrimSE.exe` 后很快自行退出。
//! 如果管理器只等待直接创建的 loader 句柄，就会在游戏刚开始运行时误判“程序已结束”。
//! 这里通过安全封装提供进程树快照与后代进程句柄，业务层无需接触 Win32 FFI。
//!
//! 为避免游戏崩溃后仍被系统崩溃报告进程或复用的 PID 拖住运行态：
//! - 后代进程按打开的真实句柄跟踪存活状态，记录其崩溃退出码；
//! - 过滤 `WerFault.exe` / `WerFaultSecure.exe` 等 Windows 崩溃报告进程。

use std::collections::BTreeMap;

use crate::ffi;
use crate::worker::VfsError;

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const STILL_ACTIVE: u32 = 259;

#[derive(Debug, Clone)]
struct SnapshotEntry {
    pid: u32,
    ppid: u32,
    exe: String,
}

fn wide_name_to_string(name: &[u16]) -> String {
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    String::from_utf16_lossy(&name[..end])
}

/// 读取当前系统进程 `(PID, 父 PID, 映像名)` 列表。
fn snapshot_processes() -> Result<Vec<SnapshotEntry>, VfsError> {
    let mut out = Vec::new();
    // SAFETY: 快照句柄在函数末尾统一关闭；条目结构按 Windows ABI 定义。
    unsafe {
        let snap = ffi::CreateToolhelp32Snapshot(ffi::TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return Err(VfsError(format!(
                "CreateToolhelp32Snapshot 失败：{}",
                ffi::format_last_error(ffi::get_last_error())
            )));
        }
        let mut entry = ffi::ProcessEntry32W::zeroed();
        let mut ok = ffi::Process32FirstW(snap, &mut entry);
        if ok == 0 {
            let err = ffi::format_last_error(ffi::get_last_error());
            ffi::CloseHandle(snap);
            return Err(VfsError(format!("Process32FirstW 失败：{err}")));
        }
        while ok != 0 {
            out.push(SnapshotEntry {
                pid: entry.th32ProcessID,
                ppid: entry.th32ParentProcessID,
                exe: wide_name_to_string(&entry.szExeFile),
            });
            entry.dwSize = std::mem::size_of::<ffi::ProcessEntry32W>() as ffi::Dword;
            ok = ffi::Process32NextW(snap, &mut entry);
        }
        ffi::CloseHandle(snap);
    }
    Ok(out)
}

/// Windows 崩溃报告/错误对话框进程不计入游戏进程树，否则闪退后会被长期拖住运行态。
fn is_ignored_descendant(exe_name: &str) -> bool {
    matches!(
        exe_name.trim().to_ascii_lowercase().as_str(),
        "werfault.exe" | "werfaultsecure.exe" | "dwwin.exe"
    )
}

fn is_crash_exit_code(code: u32) -> bool {
    code >= 0xC000_0000 && code != u32::MAX
}

struct OwnedProcessHandle(ffi::Handle);

impl OwnedProcessHandle {
    fn raw(&self) -> ffi::Handle {
        self.0
    }

    fn is_signaled(&self) -> bool {
        // SAFETY: 句柄由本结构拥有且尚未关闭。
        unsafe { ffi::WaitForSingleObject(self.raw(), 0) == ffi::WAIT_OBJECT_0 }
    }
}

impl Drop for OwnedProcessHandle {
    fn drop(&mut self) {
        // SAFETY: 句柄由本结构唯一拥有。
        unsafe {
            ffi::CloseHandle(self.raw());
        }
    }
}

impl std::fmt::Debug for OwnedProcessHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OwnedProcessHandle({:?})", self.0)
    }
}

fn open_process_handle(pid: u32) -> Option<OwnedProcessHandle> {
    // SAFETY: 仅请求查询与等待权限，不向目标进程写入。
    let handle = unsafe {
        ffi::OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid)
    };
    if handle.is_null() {
        None
    } else {
        Some(OwnedProcessHandle(handle))
    }
}

fn process_exit_code(handle: &OwnedProcessHandle) -> Option<u32> {
    let mut code = 0u32;
    // SAFETY: 句柄有效。
    let ok = unsafe { ffi::GetExitCodeProcess(handle.raw(), &mut code) };
    (ok != 0 && code != STILL_ACTIVE).then_some(code)
}

#[derive(Debug)]
struct TrackedProcess {
    handle: Option<OwnedProcessHandle>,
    is_root: bool,
    exited: bool,
}

/// 跟踪某个根进程及其全部后代进程的存活情况。
#[derive(Debug)]
pub struct ProcessTreeTracker {
    root_pid: u32,
    tracked: BTreeMap<u32, TrackedProcess>,
    last_descendant_crash_code: Option<u32>,
}

impl ProcessTreeTracker {
    pub fn new(root_pid: u32) -> Self {
        let handle = open_process_handle(root_pid);
        let mut tracked = BTreeMap::new();
        tracked.insert(
            root_pid,
            TrackedProcess {
                handle,
                is_root: true,
                exited: false,
            },
        );
        Self {
            root_pid,
            tracked,
            last_descendant_crash_code: None,
        }
    }

    pub fn root_pid(&self) -> u32 {
        self.root_pid
    }

    /// 刷新进程树，返回当前仍在运行的所有被跟踪 PID（包含根进程自身，若仍存活）。
    pub fn refresh(&mut self) -> Result<Vec<u32>, VfsError> {
        let entries = snapshot_processes()?;
        let mut latest_crash: Option<u32> = None;
        for (&pid, tracked) in self.tracked.iter_mut() {
            if tracked.exited {
                continue;
            }
            if let Some(handle) = &tracked.handle {
                if handle.is_signaled() {
                    tracked.exited = true;
                    if !tracked.is_root {
                        if let Some(code) = process_exit_code(handle) {
                            if is_crash_exit_code(code) {
                                latest_crash = Some(code);
                            }
                        }
                    }
                }
            } else if !entries.iter().any(|e| e.pid == pid) {
                tracked.exited = true;
            }
        }
        if let Some(code) = latest_crash {
            self.last_descendant_crash_code = Some(code);
        }

        // 发现所有以已跟踪进程（含已经退出的父启动器）为祖先的后代进程；
        // 已退出父进程的 PID 仍保留在 tracked 中用于 PPID 关联，但不会计入存活。
        loop {
            let mut additions: Vec<u32> = Vec::new();
            for entry in &entries {
                if entry.pid == 0
                    || self.tracked.contains_key(&entry.pid)
                    || is_ignored_descendant(&entry.exe)
                {
                    continue;
                }
                if self.tracked.contains_key(&entry.ppid) {
                    additions.push(entry.pid);
                }
            }
            if additions.is_empty() {
                break;
            }
            for pid in additions {
                if self.tracked.contains_key(&pid) {
                    continue;
                }
                let handle = open_process_handle(pid);
                let mut exited = false;
                if let Some(h) = &handle {
                    if h.is_signaled() {
                        exited = true;
                        if let Some(code) = process_exit_code(h) {
                            if is_crash_exit_code(code) {
                                self.last_descendant_crash_code = Some(code);
                            }
                        }
                    }
                }
                self.tracked.insert(
                    pid,
                    TrackedProcess {
                        handle,
                        is_root: false,
                        exited,
                    },
                );
            }
        }

        let alive = self
            .tracked
            .iter()
            .filter_map(|(&pid, tracked)| {
                if tracked.exited {
                    return None;
                }
                if let Some(handle) = &tracked.handle {
                    if handle.is_signaled() {
                        return None;
                    }
                    Some(pid)
                } else {
                    // 无法打开句柄（例如根进程启动后立即退出）时退回快照判断。
                    entries.iter().any(|e| e.pid == pid).then_some(pid)
                }
            })
            .collect();
        Ok(alive)
    }

    /// 已发现并持续跟踪的 PID（含根进程）。
    pub fn tracked_pids(&self) -> Vec<u32> {
        self.tracked.keys().copied().collect()
    }

    /// 整合根进程退出码与后代游戏进程崩溃码：根正常退出（如 SKSE loader 返回 0）
    /// 但游戏子进程以 Windows 异常码崩溃时，上报游戏崩溃码供界面识别。
    pub fn preferred_exit_code(&self, root_code: u32) -> u32 {
        if root_code != 0 {
            return root_code;
        }
        self.last_descendant_crash_code.unwrap_or(root_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_windows_crash_reporter_processes() {
        assert!(is_ignored_descendant("WerFault.exe"));
        assert!(is_ignored_descendant("werfaultsecure.exe"));
        assert!(is_ignored_descendant("dwwin.exe"));
        assert!(!is_ignored_descendant("SkyrimSE.exe"));
        assert!(!is_ignored_descendant("skse64_loader.exe"));
    }

    #[test]
    fn classifies_crash_exit_codes() {
        assert!(is_crash_exit_code(0xC000_0005));
        assert!(is_crash_exit_code(0xC000_0409));
        assert!(!is_crash_exit_code(0));
        assert!(!is_crash_exit_code(1));
        assert!(!is_crash_exit_code(u32::MAX));
    }

    #[test]
    fn snapshot_reports_current_process_as_alive() {
        let pid = unsafe { ffi::GetCurrentProcessId() };
        let mut tracker = ProcessTreeTracker::new(pid);
        let alive = tracker.refresh().expect("进程快照应成功");
        assert!(alive.contains(&pid), "当前进程应出现在快照中：{alive:?}");
        assert_eq!(tracker.tracked_pids()[0], pid);
    }

    #[test]
    fn preferred_exit_code_prefers_gaming_child_crash_over_loader_zero() {
        let pid = unsafe { ffi::GetCurrentProcessId() };
        let mut tracker = ProcessTreeTracker::new(pid);
        tracker.last_descendant_crash_code = Some(0xC000_0005);
        assert_eq!(tracker.preferred_exit_code(0), 0xC000_0005);
        assert_eq!(tracker.preferred_exit_code(2), 2);
        tracker.last_descendant_crash_code = None;
        assert_eq!(tracker.preferred_exit_code(0), 0);
    }
}
