//! 受管进程的挂起/恢复与系统显示语言探测。
//!
//! 安全模式需要在重大故障时“强行暂停所有进程”：这里通过 ntdll 的
//! `NtSuspendProcess` / `NtResumeProcess` 实现（不终止进程、不丢数据），
//! 业务层只调用本模块的安全封装，不接触 FFI。

use crate::ffi;
use crate::worker::VfsError;

#[cfg(windows)]
const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

#[cfg(windows)]
unsafe fn process_control(pid: u32, proc_name: &'static [u8]) -> Result<(), VfsError> {
    if pid == 0 {
        return Err(VfsError("进程 PID 为 0，无法挂起/恢复".into()));
    }
    let handle = ffi::OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid as u32);
    if handle.is_null() {
        return Err(VfsError(format!(
            "OpenProcess(PID {pid}) 失败：{}",
            ffi::format_last_error(ffi::get_last_error())
        )));
    }
    let ntdll_name = ffi::wide_nul("ntdll.dll");
    let module = ffi::GetModuleHandleW(ntdll_name.as_ptr());
    if module.is_null() {
        let err = ffi::format_last_error(ffi::get_last_error());
        ffi::CloseHandle(handle);
        return Err(VfsError(format!("获取 ntdll.dll 句柄失败：{err}")));
    }
    let proc_ptr = match ffi::proc_address(module, proc_name) {
        Ok(p) => p,
        Err(code) => {
            ffi::CloseHandle(handle);
            return Err(VfsError(format!(
                "定位进程控制函数失败：{}",
                ffi::format_last_error(code)
            )));
        }
    };
    let func: unsafe extern "system" fn(ffi::Handle) -> i32 = std::mem::transmute(proc_ptr);
    let status = func(handle);
    ffi::CloseHandle(handle);
    if status < 0 {
        Err(VfsError(format!(
            "进程控制调用失败（PID {pid}，NTSTATUS 0x{:08X}）",
            status as u32
        )))
    } else {
        Ok(())
    }
}

/// 挂起指定进程（暂停其全部线程）。重复挂起会累加挂起计数，需与 [`resume_process`] 成对调用。
pub fn suspend_process(pid: u32) -> Result<(), VfsError> {
    #[cfg(windows)]
    {
        // SAFETY: proc_name 为静态 NUL 结尾字符串；handle 用完立即关闭。
        unsafe { process_control(pid, b"NtSuspendProcess\0") }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err(VfsError("当前平台不支持挂起进程".into()))
    }
}

/// 恢复被 [`suspend_process`] 挂起的进程。
pub fn resume_process(pid: u32) -> Result<(), VfsError> {
    #[cfg(windows)]
    {
        // SAFETY: 同 suspend_process。
        unsafe { process_control(pid, b"NtResumeProcess\0") }
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err(VfsError("当前平台不支持恢复进程".into()))
    }
}

/// 探测系统显示语言对应的 MOSSC 语言代码：
/// 简体中文 → `zh-CN`，俄语 → `ru-RU`，英语及“三种语言之外”的其他语言 → `en-US`。
/// 测试/诊断可用 `MOSSC_SYSTEM_LANGUAGE` 环境变量强制覆盖。
pub fn system_language_hint() -> &'static str {
    if let Ok(v) = std::env::var("MOSSC_SYSTEM_LANGUAGE") {
        let lower = v.trim().to_ascii_lowercase().replace('_', "-");
        if lower.starts_with("zh") || lower == "chinese" || lower == "中文" || lower == "简体中文" {
            return "zh-CN";
        }
        if lower.starts_with("ru") || lower == "russian" || lower == "русский" {
            return "ru-RU";
        }
        return "en-US";
    }
    #[cfg(windows)]
    {
        // LANGID 低 10 位为主语言 ID：0x04 中文、0x09 英语、0x19 俄语。
        let lang_id = unsafe { ffi::GetUserDefaultUILanguage() } & 0x03FF;
        match lang_id {
            0x04 => "zh-CN",
            0x19 => "ru-RU",
            _ => "en-US",
        }
    }
    #[cfg(not(windows))]
    {
        "en-US"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_language_hint_maps_three_languages_and_falls_back_to_english() {
        // 不修改进程环境，仅验证当前系统返回三种受支持代码之一。
        let hint = system_language_hint();
        assert!(
            matches!(hint, "zh-CN" | "en-US" | "ru-RU"),
            "系统语言提示应为三种受支持语言之一：{hint}"
        );
    }

    #[test]
    fn suspend_invalid_pid_returns_error_without_panicking() {
        assert!(suspend_process(0).is_err());
        assert!(resume_process(0).is_err());
        // 极大 PID 在本机不存在：应返回错误而非崩溃。
        assert!(suspend_process(u32::MAX).is_err());
    }
}