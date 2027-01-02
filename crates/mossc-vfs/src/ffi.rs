//! 极简 Win32 FFI 与结构定义（`mossc-vfs` 是工作区唯一允许 `unsafe` 的 crate）。
//!
//! 只声明本项目真正使用的 API；不引入 `windows-sys` 等外部依赖。

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

pub type Handle = *mut c_void;
pub type Dword = u32;
pub type Word = u16;
pub type Bool = i32;

pub const WAIT_OBJECT_0: Dword = 0x0;
pub const WAIT_TIMEOUT: Dword = 0x102;

pub const CREATE_SUSPENDED: Dword = 0x0000_0004;
pub const CREATE_BREAKAWAY_FROM_JOB: Dword = 0x0100_0000;
pub const CREATE_NO_WINDOW: Dword = 0x0800_0000;

pub const TH32CS_SNAPPROCESS: Dword = 0x0000_0002;

pub const STARTF_USESHOWWINDOW: Dword = 0x0000_0001;
pub const SW_HIDE: Word = 0;

/// `LoadLibraryExW` 的标志位：无特殊搜索，直接按完整路径加载。
pub const LOAD_LIBRARY_FLAGS: Dword = 0;

#[repr(C)]
pub struct StartupInfoW {
    cb: Dword,
    lpReserved: *mut Word,
    lpDesktop: *mut Word,
    lpTitle: *mut Word,
    dwX: Dword,
    dwY: Dword,
    dwXSize: Dword,
    dwYSize: Dword,
    dwXCountChars: Dword,
    dwYCountChars: Dword,
    dwFillAttribute: Dword,
    dwFlags: Dword,
    wShowWindow: Word,
    cbReserved2: Word,
    lpReserved2: *mut u8,
    hStdInput: Handle,
    hStdOutput: Handle,
    hStdError: Handle,
}

impl StartupInfoW {
    pub fn new(hidden: bool) -> Self {
        let mut si = Self {
            cb: std::mem::size_of::<Self>() as Dword,
            lpReserved: std::ptr::null_mut(),
            lpDesktop: std::ptr::null_mut(),
            lpTitle: std::ptr::null_mut(),
            dwX: 0,
            dwY: 0,
            dwXSize: 0,
            dwYSize: 0,
            dwXCountChars: 0,
            dwYCountChars: 0,
            dwFillAttribute: 0,
            dwFlags: 0,
            wShowWindow: 0,
            cbReserved2: 0,
            lpReserved2: std::ptr::null_mut(),
            hStdInput: std::ptr::null_mut(),
            hStdOutput: std::ptr::null_mut(),
            hStdError: std::ptr::null_mut(),
        };
        if hidden {
            si.dwFlags = STARTF_USESHOWWINDOW;
            si.wShowWindow = SW_HIDE;
        }
        si
    }
}

/// `PROCESSENTRY32W`（Toolhelp 进程快照条目）。
#[repr(C)]
pub struct ProcessEntry32W {
    pub dwSize: Dword,
    pub cntUsage: Dword,
    pub th32ProcessID: Dword,
    pub th32DefaultHeapID: usize,
    pub th32ModuleID: Dword,
    pub cntThreads: Dword,
    pub th32ParentProcessID: Dword,
    pub pcPriClassBase: i32,
    pub dwFlags: Dword,
    pub szExeFile: [Word; 260],
}

impl ProcessEntry32W {
    pub fn zeroed() -> Self {
        Self {
            dwSize: std::mem::size_of::<Self>() as Dword,
            cntUsage: 0,
            th32ProcessID: 0,
            th32DefaultHeapID: 0,
            th32ModuleID: 0,
            cntThreads: 0,
            th32ParentProcessID: 0,
            pcPriClassBase: 0,
            dwFlags: 0,
            szExeFile: [0; 260],
        }
    }
}

#[repr(C)]
pub struct ProcessInformation {
    pub hProcess: Handle,
    pub hThread: Handle,
    pub dwProcessId: Dword,
    pub dwThreadId: Dword,
}

impl ProcessInformation {
    pub fn zeroed() -> Self {
        Self {
            hProcess: std::ptr::null_mut(),
            hThread: std::ptr::null_mut(),
            dwProcessId: 0,
            dwThreadId: 0,
        }
    }
}

/// 把 Rust 字符串/路径转换为以 0 结尾的 UTF-16。
pub fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn format_last_error(code: Dword) -> String {
    let text = std::io::Error::from_raw_os_error(code as i32).to_string();
    format!("Win32 错误 {code}：{text}")
}

pub unsafe fn get_last_error() -> Dword {
    GetLastError()
}

pub unsafe fn load_library(path: &Path) -> Result<Handle, Dword> {
    let w = wide_path(path);
    let h = LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_FLAGS);
    if h.is_null() {
        Err(GetLastError())
    } else {
        Ok(h)
    }
}

pub unsafe fn proc_address(module: Handle, name: &[u8]) -> Result<*const c_void, Dword> {
    debug_assert!(name.last() == Some(&0));
    let p = GetProcAddress(module, name.as_ptr().cast());
    if p.is_null() {
        Err(GetLastError())
    } else {
        Ok(p)
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LoadLibraryExW(lpLibFileName: *const Word, hFile: Handle, dwFlags: Dword) -> Handle;
    pub fn FreeLibrary(hLibModule: Handle) -> Bool;
    pub fn GetProcAddress(hModule: Handle, lpProcName: *const u8) -> *const c_void;
    pub fn GetModuleHandleW(lpModuleName: *const Word) -> Handle;
    pub fn GetLastError() -> Dword;
    pub fn GetCurrentProcessId() -> Dword;
    pub fn ResumeThread(hThread: Handle) -> Dword;
    pub fn TerminateProcess(hProcess: Handle, uExitCode: u32) -> Bool;
    pub fn OpenProcess(
        dwDesiredAccess: Dword,
        bInheritHandle: Bool,
        dwProcessId: Dword,
    ) -> Handle;
    pub fn GetUserDefaultUILanguage() -> Word;
    pub fn WaitForSingleObject(hHandle: Handle, dwMilliseconds: Dword) -> Dword;
    pub fn GetExitCodeProcess(hProcess: Handle, lpExitCode: *mut Dword) -> Bool;
    pub fn IsWow64Process(hProcess: Handle, wow64Process: *mut Bool) -> Bool;
    pub fn CloseHandle(hObject: Handle) -> Bool;
    pub fn CreateToolhelp32Snapshot(dwFlags: Dword, th32ProcessID: Dword) -> Handle;
    pub fn Process32FirstW(hSnapshot: Handle, lppe: *mut ProcessEntry32W) -> Bool;
    pub fn Process32NextW(hSnapshot: Handle, lppe: *mut ProcessEntry32W) -> Bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_info_layout_is_104_bytes() {
        assert_eq!(std::mem::size_of::<StartupInfoW>(), 104);
        assert_eq!(std::mem::size_of::<ProcessInformation>(), 24);
        assert_eq!(std::mem::offset_of!(ProcessInformation, dwProcessId), 16);
    }

    #[test]
    fn wide_conversion_adds_nul() {
        let w = wide_nul("abc");
        assert_eq!(w, vec![0x61, 0x62, 0x63, 0]);
    }
}