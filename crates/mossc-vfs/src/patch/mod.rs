//! Parallel USVFS 1.1.0 Portable 运行期兼容层（工程唯一允许修补 USVFS 的位置）。
//!
//! 上游原件保存在 `third_party/parallel-usvfs`（只读、禁止修改）。本模块只保留
//! 一条正常启动路径，不再保留挂起期内存 detour / 机器码注入回退：
//!
//! 1. [`runtime_dll`]：为 Parallel USVFS 1.1.0 Portable 预构建在系统临时目录生成
//!    静态兼容副本，修正 `hook_SetFileAttributesW` 重入跳板与内嵌 udis86 `clear_insn`
//!    的操作数清零；修复随 DLL 文件副本加载，覆盖顶层进程与 USVFS 自动注入的所有子进程；
//! 2. [`prepare_suspended_process`]：`usvfsCreateProcessHooked` 返回挂起进程后，由本模块
//!    确认目标位数与运行副本状态并恢复主线程。32 位目标跳过，运行副本不是已知预构建时
//!    记录告警后按原始 DLL 行为启动。
//!
//! 除本模块外，其余 crate 不保留任何针对第三方二进制或系统行为的补丁式代码。

use std::path::Path;

use crate::ffi::{self, Handle};

mod runtime_dll;
pub use runtime_dll::{runtime_default_dll_path, runtime_dll_for};

/// USVFS 运行期兼容状态（诊断展示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum CompatStatus {
    /// 0：x64 目标，运行副本包含静态兼容修复。
    Applied = 0,
    /// 1：x64 目标，但运行副本不是已知的 Parallel USVFS 1.1.0 Portable 预构建，未施加修复。
    Unpatched = 1,
    /// 2：目标不是 x64 进程（WOW64），无需兼容修复。
    NotX64 = 2,
}

impl CompatStatus {
    pub fn code(self) -> u32 {
        self as u32
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Applied => "已应用（运行副本包含静态兼容修复）",
            Self::Unpatched => "未应用（运行副本不是已知 Parallel USVFS 1.1.0 Portable 预构建）",
            Self::NotX64 => "目标非 x64，无需 USVFS 兼容修复",
        }
    }
}

impl std::fmt::Display for CompatStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}（{}）", self.message(), self.code())
    }
}

/// 在 `usvfsCreateProcessHooked` 的挂起窗口内完成兼容确认并恢复目标主线程。
///
/// 行为约定：
/// - 32 位目标（WOW64）：恢复线程，返回 [`CompatStatus::NotX64`]；
/// - x64 目标且运行副本包含静态兼容修复：恢复线程，返回 [`CompatStatus::Applied`]；
/// - x64 目标但运行副本不是已知预构建：恢复线程，返回 [`CompatStatus::Unpatched`] 并附带告警；
/// - 恢复线程失败：返回 `Err(中文错误)`，调用方负责终止进程并关闭句柄。
///
/// # Safety
/// `process` 与 `thread` 必须分别是 `usvfsCreateProcessHooked` 返回的挂起进程/主线程句柄，
/// 调用后线程已被恢复，不得在返回 `Ok` 后再次调用 `ResumeThread`。
pub unsafe fn prepare_suspended_process(
    process: Handle,
    thread: Handle,
    dll_path: &Path,
) -> Result<(CompatStatus, Option<String>), String> {
    let resume = || -> Result<(), String> {
        if unsafe { ffi::ResumeThread(thread) } == u32::MAX {
            let e = unsafe { ffi::get_last_error() };
            Err(format!(
                "ResumeThread 失败：{}",
                ffi::format_last_error(e)
            ))
        } else {
            Ok(())
        }
    };

    let mut wow64: ffi::Bool = 0;
    let is_wow64 = unsafe { ffi::IsWow64Process(process, &mut wow64) } != 0 && wow64 != 0;
    if is_wow64 {
        resume()?;
        return Ok((CompatStatus::NotX64, None));
    }

    if runtime_dll::has_static_patches(dll_path) {
        resume()?;
        return Ok((CompatStatus::Applied, None));
    }

    resume()?;
    Ok((
        CompatStatus::Unpatched,
        Some(format!(
            "USVFS 运行副本未包含静态兼容修复（{}），按原始 DLL 行为启动",
            dll_path.display()
        )),
    ))
}
