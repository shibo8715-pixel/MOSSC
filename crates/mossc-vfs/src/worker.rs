//! 独占线程的 `VfsWorker`：进程内只 `usvfsCreateVFS` 一次，串行处理映射/强制库/启动/诊断命令。
//!
//! 设计要点：
//! - 懒加载：`VfsConfig` 只是保存参数；收到映射/强制库/启动命令时才加载 USVFS DLL 并建立会话；
//! - 实例名默认 `mossc_<pid>`；
//! - 每 15ms 排空日志队列，日志归档与钩子诊断由 `logging::SessionLog` 完成；
//! - 子进程以 `CREATE_SUSPENDED | CREATE_BREAKAWAY_FROM_JOB` 创建（breakaway 被拒时回退仅挂起），
//!   在挂起窗口内确认运行副本兼容状态后恢复线程。

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::patch::{self, CompatStatus};
use crate::ffi::{self, Handle};
use crate::logging::{self, HookDiagnostic, SessionLog};

pub const DEFAULT_INSTANCE_PREFIX: &str = "mossc_";
pub const DLL_RELATIVE_PATH: &str =
    r"third_party\parallel-usvfs\prebuilt\v1.1.0-portable\usvfs_x64.dll";
/// 安装包把上游原件原样放到安装根目录的 `tools\usvfs\` 下，保持根目录精简。
pub const INSTALLED_DLL_RELATIVE_PATH: &str = r"tools\usvfs\usvfs_x64.dll";
pub const WORKER_IDLE_DRAIN_MS: u64 = 15;

/// USVFS `LogLevel` 数值：Debug=0、Info=1、Warning=2、Error=3。
///
/// 默认使用 Info：Debug 会为子进程内的**每一次**文件 API 调用拼装参数并写入共享
/// 日志，是 Pandora 等程序在 USVFS 下启动缓慢的主要原因；Info 仍保留“钩子安装”
/// “existing hook”等面板需要的诊断行。排查问题时可用环境变量
/// `MOSSC_USVFS_LOG_LEVEL=debug` 临时恢复完整日志。
const USVFS_LOG_LEVEL_INFO: u8 = 1;

fn configured_usvfs_log_level() -> u8 {
    parse_usvfs_log_level(std::env::var("MOSSC_USVFS_LOG_LEVEL").ok().as_deref())
}

fn parse_usvfs_log_level(raw: Option<&str>) -> u8 {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("debug") | Some("0") => 0,
        Some("warning") | Some("warn") | Some("2") => 2,
        Some("error") | Some("3") => 3,
        _ => USVFS_LOG_LEVEL_INFO,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VfsMapping {
    Directory { source: PathBuf, destination: PathBuf, flags: u32 },
    File { source: PathBuf, destination: PathBuf, flags: u32 },
}

impl VfsMapping {
    pub fn directory(source: impl Into<PathBuf>, destination: impl Into<PathBuf>, flags: u32) -> Self {
        Self::Directory {
            source: source.into(),
            destination: destination.into(),
            flags,
        }
    }

    pub fn file(source: impl Into<PathBuf>, destination: impl Into<PathBuf>, flags: u32) -> Self {
        Self::File {
            source: source.into(),
            destination: destination.into(),
            flags,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpawnRequest {
    pub executable: PathBuf,
    pub arguments: String,
    pub working_dir: Option<PathBuf>,
    /// 隐藏窗口（`STARTF_USESHOWWINDOW` + `SW_HIDE`）。注意：所有 VFS 子进程都会附加
/// `CREATE_NO_WINDOW` 以避免控制台程序闪出黑框；GUI 程序忽略该标志，`hidden=false` 时
/// 不设置 `SW_HIDE`，不影响游戏等窗口正常显示。
    pub hidden: bool,
}

impl SpawnRequest {
    pub fn new(executable: impl Into<PathBuf>, arguments: impl Into<String>) -> Self {
        Self {
            executable: executable.into(),
            arguments: arguments.into(),
            working_dir: None,
            hidden: false,
        }
    }

    pub fn working_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.working_dir = Some(dir.into());
        self
    }

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }
}

/// 构造传给 CreateProcess/`usvfsCreateProcessHooked` 的完整命令行字符串。
pub fn build_command_line(executable: &Path, arguments: &str) -> String {
    let exe = executable.to_string_lossy();
    let needs_quotes = exe.chars().any(|c| c.is_whitespace() || c == '"');
    let head = if needs_quotes {
        format!("\"{}\"", exe.replace('"', "\\\""))
    } else {
        exe.into_owned()
    };
    let args = arguments.trim();
    if args.is_empty() {
        head
    } else {
        format!("{head} {args}")
    }
}

fn find_dll_in_bases(bases: &[PathBuf]) -> Option<PathBuf> {
    for base in bases {
        for rel in [INSTALLED_DLL_RELATIVE_PATH, DLL_RELATIVE_PATH] {
            let cand = base.join(rel);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// 找到默认的 USVFS DLL：先看环境变量，再从 exe/当前目录向上找安装布局
/// (`tools\usvfs\usvfs_x64.dll`) 与开发工程布局 (`third_party\...\usvfs_x64.dll`)。
pub fn default_dll_path() -> PathBuf {
    for key in ["MOSSC_USVFS_DLL", "MOSS_USVFS_DLL"] {
        if let Some(v) = std::env::var_os(key) {
            if !v.is_empty() {
                return PathBuf::from(v);
            }
        }
    }
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent().map(Path::to_path_buf);
        for _ in 0..6 {
            let Some(dir) = cur else { break };
            bases.push(dir.clone());
            cur = dir.parent().map(Path::to_path_buf);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let mut cur = Some(cwd);
        for _ in 0..6 {
            let Some(dir) = cur else { break };
            bases.push(dir.clone());
            cur = dir.parent().map(Path::to_path_buf);
        }
    }
    if let Some(found) = find_dll_in_bases(&bases) {
        return found;
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(DLL_RELATIVE_PATH)
}

#[derive(Debug, Clone)]
pub struct VfsConfig {
    pub dll_path: PathBuf,
    pub log_path: Option<PathBuf>,
    pub instance_name: Option<String>,
}

impl VfsConfig {
    pub fn new(log_path: Option<PathBuf>) -> Self {
        Self {
            // 自动准备带 SetFileAttributesW 兼容补丁的运行期 USVFS 副本；
            // 非已知预构建时 runtime_dll_for 会原样返回原始路径。
            dll_path: patch::runtime_dll_for(&default_dll_path()),
            log_path,
            instance_name: None,
        }
    }

    pub fn with_dll(mut self, dll_path: impl Into<PathBuf>) -> Self {
        self.dll_path = dll_path.into();
        self
    }

    pub fn with_instance_name(mut self, name: impl Into<String>) -> Self {
        self.instance_name = Some(name.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsError(pub String);

impl std::fmt::Display for VfsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VfsError {}

impl From<std::io::Error> for VfsError {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsDiagnostics {
    pub session_active: bool,
    pub instance_name: String,
    pub dll_path: PathBuf,
    pub log_path: Option<PathBuf>,
    pub total_lines: u64,
    pub log_bytes: u64,
    pub log_write_stopped: bool,
    pub hooks: Vec<HookDiagnostic>,
    pub suspect_count: usize,
    pub recent_lines: Vec<String>,
    pub warnings: Vec<String>,
    pub last_compat: Option<CompatStatus>,
}

impl VfsDiagnostics {
    /// 给 CLI / UI 使用的可读文本摘要（最近日志只附末尾 60 行）。
    pub fn format_report(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::new();
        let _ = writeln!(s, "VFS 会话：{}", if self.session_active { "已建立" } else { "未建立" });
        let _ = writeln!(s, "实例名：{}", self.instance_name);
        let _ = writeln!(s, "VFS 动态库：{}", self.dll_path.display());
        match &self.log_path {
            Some(p) => {
                let _ = writeln!(
                    s,
                    "会话日志：{}（{} 字节，写盘{}）",
                    p.display(),
                    self.log_bytes,
                    if self.log_write_stopped { "已到上限停止" } else { "正常" }
                );
            }
            None => {
                let _ = writeln!(s, "会话日志：未启用文件输出");
            }
        }
        let _ = writeln!(s, "累计日志行：{}", self.total_lines);
        let _ = writeln!(
            s,
            "钩子诊断：{} 条（可疑地址 {} 条）",
            self.hooks.len(),
            self.suspect_count
        );
        if let Some(c) = self.last_compat {
            let _ = writeln!(s, "最近一次兼容状态：{c}");
        }
        if !self.warnings.is_empty() {
            let _ = writeln!(s, "警告（{} 条）：", self.warnings.len());
            for w in &self.warnings {
                let _ = writeln!(s, "  - {w}");
            }
        }
        if !self.recent_lines.is_empty() {
            let start = self.recent_lines.len().saturating_sub(60);
            let _ = writeln!(s, "最近日志（末尾 {} 行）：", self.recent_lines.len() - start);
            for line in &self.recent_lines[start..] {
                let _ = writeln!(s, "  {line}");
            }
        }
        s.trim_end().to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingUpdateOutcome {
    /// 本轮映射已完整应用。
    Applied,
    /// 等待期间出现更新的映射请求，本轮在条目之间安全中止（当前树已清空）。
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitOutcome {
    Exited(u32),
    TimedOut,
}

struct SendHandle(isize);

impl SendHandle {
    fn new(h: Handle) -> Self {
        Self(h as isize)
    }

    fn raw(&self) -> Handle {
        self.0 as Handle
    }
}

// SAFETY: Win32 内核句柄可在进程内任意线程使用，关闭由 Drop 唯一负责。
unsafe impl Send for SendHandle {}

/// 由 `VfsWorker::spawn` 返回的已启动进程；Drop 时关闭本进程持有的句柄。
pub struct SpawnedProcess {
    pid: u32,
    process: SendHandle,
    thread: SendHandle,
    compat: CompatStatus,
}

impl SpawnedProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn compat(&self) -> CompatStatus {
        self.compat
    }

    pub fn wait(&self, timeout_ms: u32) -> Result<WaitOutcome, VfsError> {
        // SAFETY: 句柄由本结构拥有且尚未关闭。
        let r = unsafe { ffi::WaitForSingleObject(self.process.raw(), timeout_ms) };
        match r {
            ffi::WAIT_OBJECT_0 => Ok(WaitOutcome::Exited(self.exit_code()?)),
            ffi::WAIT_TIMEOUT => Ok(WaitOutcome::TimedOut),
            other => Err(VfsError(format!("WaitForSingleObject 返回 0x{other:X}"))),
        }
    }

    pub fn exit_code(&self) -> Result<u32, VfsError> {
        let mut code = 0u32;
        // SAFETY: process 是有效进程句柄。
        if unsafe { ffi::GetExitCodeProcess(self.process.raw(), &mut code) } == 0 {
            return Err(VfsError(format!(
                "GetExitCodeProcess 失败：{}",
                ffi::format_last_error(unsafe { ffi::get_last_error() })
            )));
        }
        Ok(code)
    }

    pub fn terminate(&self, code: u32) -> Result<(), VfsError> {
        // SAFETY: process 是有效进程句柄。
        if unsafe { ffi::TerminateProcess(self.process.raw(), code) } == 0 {
            return Err(VfsError(format!(
                "TerminateProcess 失败：{}",
                ffi::format_last_error(unsafe { ffi::get_last_error() })
            )));
        }
        Ok(())
    }
}

impl Drop for SpawnedProcess {
    fn drop(&mut self) {
        // SAFETY: 两个句柄由本结构唯一拥有。
        unsafe {
            ffi::CloseHandle(self.process.raw());
            ffi::CloseHandle(self.thread.raw());
        }
    }
}

// ---------------------------------------------------------------------------
// USVFS 动态导出
// ---------------------------------------------------------------------------

type FnCreateParameters = unsafe extern "system" fn() -> *mut c_void;
type FnFreeParameters = unsafe extern "system" fn(*mut c_void);
type FnSetInstanceName = unsafe extern "system" fn(*mut c_void, *const u8);
type FnSetLogLevel = unsafe extern "system" fn(*mut c_void, u8);
type FnSetDebugMode = unsafe extern "system" fn(*mut c_void, ffi::Bool);
type FnSetCrashDumpType = unsafe extern "system" fn(*mut c_void, u8);
type FnInitLogging = unsafe extern "system" fn(u8);
type FnCreateVfs = unsafe extern "system" fn(*const c_void) -> ffi::Bool;
type FnDisconnectVfs = unsafe extern "system" fn();
type FnGetLogMessages = unsafe extern "system" fn(*mut u8, usize, u8) -> u8;
type FnClearVirtualMappings = unsafe extern "system" fn();
type FnVirtualLink = unsafe extern "system" fn(*const u16, *const u16, u32) -> ffi::Bool;
type FnForceLoadLibrary = unsafe extern "system" fn(*const u16, *const u16);
type FnClearForceLoads = unsafe extern "system" fn();
type FnCreateProcessHooked = unsafe extern "system" fn(
    *const u16,
    *mut u16,
    *const c_void,
    *const c_void,
    ffi::Bool,
    ffi::Dword,
    *const c_void,
    *const u16,
    *const ffi::StartupInfoW,
    *mut ffi::ProcessInformation,
) -> ffi::Bool;

struct UsvfsApi {
    module: Handle,
    create_parameters: FnCreateParameters,
    free_parameters: FnFreeParameters,
    set_instance_name: FnSetInstanceName,
    set_log_level: FnSetLogLevel,
    set_debug_mode: FnSetDebugMode,
    set_crash_dump_type: FnSetCrashDumpType,
    init_logging: FnInitLogging,
    create_vfs: FnCreateVfs,
    disconnect_vfs: FnDisconnectVfs,
    get_log_messages: FnGetLogMessages,
    clear_virtual_mappings: FnClearVirtualMappings,
    link_directory_static: FnVirtualLink,
    link_file: FnVirtualLink,
    force_load_library: FnForceLoadLibrary,
    clear_force_loads: FnClearForceLoads,
    create_process_hooked: FnCreateProcessHooked,
}

impl UsvfsApi {
    unsafe fn load(dll_path: &Path) -> Result<Self, VfsError> {
        if !dll_path.is_file() {
            return Err(VfsError(format!(
                "USVFS DLL 不存在：{}；可用环境变量 MOSSC_USVFS_DLL 指定",
                dll_path.display()
            )));
        }
        let module = ffi::load_library(dll_path).map_err(|e| {
            VfsError(format!(
                "加载 USVFS DLL 失败（{}）：{}",
                dll_path.display(),
                ffi::format_last_error(e)
            ))
        })?;

        unsafe fn sym<T: Copy>(module: Handle, module_name: &str, name: &[u8]) -> Result<T, VfsError> {
            let ptr = ffi::proc_address(module, name).map_err(|e| {
                VfsError(format!(
                    "USVFS DLL 缺少导出 {}：{}",
                    String::from_utf8_lossy(&name[..name.len().saturating_sub(1)]),
                    ffi::format_last_error(e)
                ))
            })?;
            let _ = module_name;
            debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of::<*const c_void>());
            Ok(std::mem::transmute_copy(&ptr))
        }

        let api = Self {
            module,
            create_parameters: sym(module, "usvfsCreateParameters", b"usvfsCreateParameters\0")?,
            free_parameters: sym(module, "usvfsFreeParameters", b"usvfsFreeParameters\0")?,
            set_instance_name: sym(module, "usvfsSetInstanceName", b"usvfsSetInstanceName\0")?,
            set_log_level: sym(module, "usvfsSetLogLevel", b"usvfsSetLogLevel\0")?,
            set_debug_mode: sym(module, "usvfsSetDebugMode", b"usvfsSetDebugMode\0")?,
            set_crash_dump_type: sym(module, "usvfsSetCrashDumpType", b"usvfsSetCrashDumpType\0")?,
            init_logging: sym(module, "usvfsInitLogging", b"usvfsInitLogging\0")?,
            create_vfs: sym(module, "usvfsCreateVFS", b"usvfsCreateVFS\0")?,
            disconnect_vfs: sym(module, "usvfsDisconnectVFS", b"usvfsDisconnectVFS\0")?,
            get_log_messages: sym(module, "usvfsGetLogMessages", b"usvfsGetLogMessages\0")?,
            clear_virtual_mappings: sym(
                module,
                "usvfsClearVirtualMappings",
                b"usvfsClearVirtualMappings\0",
            )?,
            link_directory_static: sym(
                module,
                "usvfsVirtualLinkDirectoryStatic",
                b"usvfsVirtualLinkDirectoryStatic\0",
            )?,
            link_file: sym(module, "usvfsVirtualLinkFile", b"usvfsVirtualLinkFile\0")?,
            force_load_library: sym(module, "usvfsForceLoadLibrary", b"usvfsForceLoadLibrary\0")?,
            clear_force_loads: sym(
                module,
                "usvfsClearLibraryForceLoads",
                b"usvfsClearLibraryForceLoads\0",
            )?,
            create_process_hooked: sym(
                module,
                "usvfsCreateProcessHooked",
                b"usvfsCreateProcessHooked\0",
            )?,
        };
        Ok(api)
    }
}

impl Drop for UsvfsApi {
    fn drop(&mut self) {
        // SAFETY: module 由本结构唯一加载。
        unsafe {
            ffi::FreeLibrary(self.module);
        }
    }
}

struct RuntimeSession {
    api: UsvfsApi,
    log: SessionLog,
    dll_path: PathBuf,
    log_path: Option<PathBuf>,
    instance_name: String,
    warnings: Vec<String>,
    last_compat: Option<CompatStatus>,
}

impl RuntimeSession {
    fn start(config: &VfsConfig) -> Result<Self, VfsError> {
        let api = unsafe { UsvfsApi::load(&config.dll_path) }?;
        let instance_name = config
            .instance_name
            .clone()
            .unwrap_or_else(|| format!("{DEFAULT_INSTANCE_PREFIX}{}", unsafe {
                ffi::GetCurrentProcessId()
            }));
        let mut name_c = instance_name.as_bytes().to_vec();
        name_c.push(0);

        let log = SessionLog::new(config.log_path.as_deref())
            .map_err(|e| VfsError(format!("创建会话日志失败：{e}")))?;

        // 日志共享内存必须先于 create_vfs 初始化，子进程才能连接同一个 shm logger。
        unsafe {
            (api.init_logging)(0);
        }
        let params = unsafe { (api.create_parameters)() };
        if params.is_null() {
            return Err(VfsError("usvfsCreateParameters 返回空指针".into()));
        }
        unsafe {
            (api.set_instance_name)(params, name_c.as_ptr());
            (api.set_log_level)(params, configured_usvfs_log_level());
            (api.set_debug_mode)(params, 0);
            (api.set_crash_dump_type)(params, 0); // CrashDumpsType::None
        }
        let created = unsafe { (api.create_vfs)(params) };
        unsafe {
            (api.free_parameters)(params);
        }
        if created == 0 {
            let e = unsafe { ffi::get_last_error() };
            return Err(VfsError(format!(
                "usvfsCreateVFS 失败：{}",
                ffi::format_last_error(e)
            )));
        }
        Ok(Self {
            api,
            log,
            dll_path: config.dll_path.clone(),
            log_path: config.log_path.clone(),
            instance_name,
            warnings: Vec::new(),
            last_compat: None,
        })
    }

    fn drain_logs(&mut self) {
        let fetch = self.api.get_log_messages;
        self.log.drain_with(|buf| {
            buf.fill(0);
            // SAFETY: buf 是有效可写切片，fetch 为已解析的 USVFS 导出。
            let got = unsafe { fetch(buf.as_mut_ptr(), buf.len(), 0) };
            if got == 0 {
                return None;
            }
            let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            if len == 0 { None } else { Some(len) }
        });
        self.log.finish_pending();
    }

    /// 清空重建映射，并在每条映射之间检查是否已被更新的请求取代。
    /// 取消或出错时都会再次清空，绝不让半成品映射残留在会话里。
    fn update_mappings_cancellable(
        &mut self,
        mappings: &[VfsMapping],
        should_cancel: impl Fn() -> bool,
    ) -> Result<MappingUpdateOutcome, VfsError> {
        if should_cancel() {
            return Ok(MappingUpdateOutcome::Superseded);
        }
        // SAFETY: 无参数导出，由 USVFS 工作线程串行调用。
        unsafe {
            (self.api.clear_virtual_mappings)();
        }
        match self.apply_mappings_cancellable(mappings, &should_cancel) {
            Ok(outcome) => {
                if outcome == MappingUpdateOutcome::Superseded {
                    // SAFETY: 清掉已构建一半的映射，保证会话保持干净的“无映射”状态。
                    unsafe {
                        (self.api.clear_virtual_mappings)();
                    }
                }
                Ok(outcome)
            }
            Err(e) => {
                // SAFETY: 失败时清掉部分映射，避免后续进程误用不完整视图。
                unsafe {
                    (self.api.clear_virtual_mappings)();
                }
                Err(e)
            }
        }
    }

    /// 在现有虚拟映射之上追加/覆盖映射（不清空已有映射）。
    /// 用于自定义输出模组的增量切换：只重定向输出目录创建目标并覆盖冲突文件，避免全量重建。
    fn apply_mappings(&mut self, mappings: &[VfsMapping]) -> Result<(), VfsError> {
        self.apply_mappings_cancellable(mappings, &|| false).map(|_| ())
    }

    fn apply_mappings_cancellable(
        &self,
        mappings: &[VfsMapping],
        should_cancel: &dyn Fn() -> bool,
    ) -> Result<MappingUpdateOutcome, VfsError> {
        let api = &self.api;
        apply_mappings_until_cancelled(
            mappings,
            |mapping| match mapping {
                VfsMapping::Directory { source, destination, flags } => {
                    let src = ffi::wide_path(source);
                    let dst = ffi::wide_path(destination);
                    // SAFETY: 两个 UTF-16 缓冲区均以 0 结尾且在本调用期间存活。
                    let ok = unsafe {
                        (api.link_directory_static)(src.as_ptr(), dst.as_ptr(), *flags)
                    };
                    if ok == 0 {
                        let e = unsafe { ffi::get_last_error() };
                        return Err(VfsError(format!(
                            "添加目录映射失败（{} → {}）：{}",
                            source.display(),
                            destination.display(),
                            ffi::format_last_error(e)
                        )));
                    }
                    Ok(())
                }
                VfsMapping::File { source, destination, flags } => {
                    let src = ffi::wide_path(source);
                    let dst = ffi::wide_path(destination);
                    let ok = unsafe { (api.link_file)(src.as_ptr(), dst.as_ptr(), *flags) };
                    if ok == 0 {
                        let e = unsafe { ffi::get_last_error() };
                        return Err(VfsError(format!(
                            "添加文件映射失败（{} → {}）：{}",
                            source.display(),
                            destination.display(),
                            ffi::format_last_error(e)
                        )));
                    }
                    Ok(())
                }
            },
            should_cancel,
        )
    }

    fn force_load(&mut self, process_name: &str, library_path: &Path) -> Result<(), VfsError> {
        let proc_w = ffi::wide_nul(process_name);
        let lib_w = ffi::wide_path(library_path);
        // SAFETY: 两个 UTF-16 缓冲区均以 0 结尾。
        unsafe {
            (self.api.force_load_library)(proc_w.as_ptr(), lib_w.as_ptr());
        }
        Ok(())
    }

    fn clear_force_loads(&mut self) {
        // SAFETY: 无参数导出。
        unsafe {
            (self.api.clear_force_loads)();
        }
    }

    fn spawn(&mut self, req: &SpawnRequest) -> Result<SpawnedProcess, VfsError> {
        if !req.executable.is_file() {
            return Err(VfsError(format!("可执行文件不存在：{}", req.executable.display())));
        }
        let command_line = build_command_line(&req.executable, &req.arguments);
        let mut cmd_w = ffi::wide_nul(&command_line);
        let app_w = ffi::wide_path(&req.executable);
        let cwd_w = req.working_dir.as_ref().map(|p| ffi::wide_path(p));
        let si = ffi::StartupInfoW::new(req.hidden);
        let mut pi = ffi::ProcessInformation::zeroed();

        // 始终附加 CREATE_NO_WINDOW：SKSE loader、Pandora、LandscapeFixer 等控制台程序经
        // usvfsCreateProcessHooked 启动时不会闪出 cmd 控制台窗口；GUI 程序会忽略该标志，
        // 且 hidden=false 时 StartupInfo 不设置 SW_HIDE，不会隐藏游戏主窗口。
        let flags = ffi::CREATE_SUSPENDED | ffi::CREATE_NO_WINDOW;
        let mut attempt_flags = flags | ffi::CREATE_BREAKAWAY_FROM_JOB;
        let mut ok = unsafe {
            (self.api.create_process_hooked)(
                app_w.as_ptr(),
                cmd_w.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                0,
                attempt_flags,
                ptr::null(),
                cwd_w.as_ref().map_or(ptr::null(), |w| w.as_ptr()),
                &si,
                &mut pi,
            )
        };
        if ok == 0 {
            // breakaway 被作业限制拒绝时回退为“仅挂起”。
            attempt_flags = flags;
            ok = unsafe {
                (self.api.create_process_hooked)(
                    app_w.as_ptr(),
                    cmd_w.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    attempt_flags,
                    ptr::null(),
                    cwd_w.as_ref().map_or(ptr::null(), |w| w.as_ptr()),
                    &si,
                    &mut pi,
                )
            };
        }
        if ok == 0 {
            let e = unsafe { ffi::get_last_error() };
            return Err(VfsError(format!(
                "usvfsCreateProcessHooked 失败（{}）：{}",
                req.executable.display(),
                ffi::format_last_error(e)
            )));
        }

        // 挂起窗口内的 USVFS 运行副本确认与线程恢复统一由 patch 模块处理。
        let (compat_status, patch_warning) = match unsafe {
            patch::prepare_suspended_process(pi.hProcess, pi.hThread, &self.dll_path)
        } {
            Ok(result) => result,
            Err(msg) => {
                unsafe {
                    ffi::TerminateProcess(pi.hProcess, 1);
                    ffi::CloseHandle(pi.hThread);
                    ffi::CloseHandle(pi.hProcess);
                }
                return Err(VfsError(msg));
            }
        };
        if let Some(warning) = patch_warning {
            self.warnings.push(warning);
        }
        self.last_compat = Some(compat_status);

        Ok(SpawnedProcess {
            pid: pi.dwProcessId,
            process: SendHandle::new(pi.hProcess),
            thread: SendHandle::new(pi.hThread),
            compat: compat_status,
        })
    }

    fn diagnostics(&mut self) -> VfsDiagnostics {
        let snap = self.log.snapshot();
        VfsDiagnostics {
            session_active: true,
            instance_name: self.instance_name.clone(),
            dll_path: self.dll_path.clone(),
            log_path: self.log_path.clone(),
            total_lines: snap.total_lines,
            log_bytes: snap.log_bytes,
            log_write_stopped: snap.log_write_stopped,
            hooks: snap.hooks,
            suspect_count: snap.suspect_count,
            recent_lines: snap.recent_lines,
            warnings: self.warnings.clone(),
            last_compat: self.last_compat,
        }
    }
}

impl Drop for RuntimeSession {
    fn drop(&mut self) {
        self.drain_logs();
        self.log.finish_pending();
        // SAFETY: 与 usvfsCreateVFS 成对调用。
        unsafe {
            (self.api.disconnect_vfs)();
        }
    }
}

fn apply_mappings_until_cancelled(
    mappings: &[VfsMapping],
    mut apply_one: impl FnMut(&VfsMapping) -> Result<(), VfsError>,
    should_cancel: impl Fn() -> bool,
) -> Result<MappingUpdateOutcome, VfsError> {
    for mapping in mappings {
        if should_cancel() {
            return Ok(MappingUpdateOutcome::Superseded);
        }
        apply_one(mapping)?;
    }
    Ok(MappingUpdateOutcome::Applied)
}

/// 映射请求代次协调器：只保留最后一次请求，旧请求在工作线程条目之间协作取消。
struct UpdateCoordinator {
    latest: AtomicU64,
    next: AtomicU64,
}

impl UpdateCoordinator {
    fn new() -> Self {
        Self {
            latest: AtomicU64::new(0),
            next: AtomicU64::new(0),
        }
    }

    fn begin(&self) -> u64 {
        let generation = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        self.latest.store(generation, Ordering::SeqCst);
        generation
    }

    fn is_latest(&self, generation: u64) -> bool {
        self.latest.load(Ordering::SeqCst) == generation
    }
}

enum VfsCommand {
    UpdateMappings {
        generation: u64,
        mappings: Vec<VfsMapping>,
        reply: mpsc::SyncSender<Result<MappingUpdateOutcome, VfsError>>,
    },
    LinkMappings(Vec<VfsMapping>, mpsc::SyncSender<Result<(), VfsError>>),
    ForceLoad(String, PathBuf, mpsc::SyncSender<Result<(), VfsError>>),
    ClearForceLoads(mpsc::SyncSender<Result<(), VfsError>>),
    Spawn(SpawnRequest, mpsc::SyncSender<Result<SpawnedProcess, VfsError>>),
    Diagnostics(mpsc::SyncSender<Result<VfsDiagnostics, VfsError>>),
    Shutdown(mpsc::SyncSender<()>),
}

pub struct VfsWorker {
    tx: Sender<VfsCommand>,
    join: Option<JoinHandle<()>>,
    config: VfsConfig,
    coordinator: Arc<UpdateCoordinator>,
}

impl VfsWorker {
    pub fn new(config: VfsConfig) -> Result<Self, VfsError> {
        let (tx, rx) = mpsc::channel();
        let thread_config = config.clone();
        let coordinator = Arc::new(UpdateCoordinator::new());
        let thread_coordinator = Arc::clone(&coordinator);
        let join = thread::Builder::new()
            .name("mossc-vfs-worker".into())
            .spawn(move || worker_main(thread_config, rx, thread_coordinator))
            .map_err(|e| VfsError(format!("启动 VFS 工作线程失败：{e}")))?;
        Ok(Self {
            tx,
            join: Some(join),
            config,
            coordinator,
        })
    }

    pub fn config(&self) -> &VfsConfig {
        &self.config
    }

    fn call<T>(
        &self,
        make: impl FnOnce(mpsc::SyncSender<Result<T, VfsError>>) -> VfsCommand,
    ) -> Result<T, VfsError> {
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.tx
            .send(make(rtx))
            .map_err(|_| VfsError("VFS 工作线程已退出".into()))?;
        rrx.recv()
            .map_err(|_| VfsError("VFS 工作线程未返回结果".into()))?
    }

    pub fn update_mappings(&self, mappings: &[VfsMapping]) -> Result<(), VfsError> {
        let list = mappings.to_vec();
        let generation = self.coordinator.begin();
        let _ = self.call(|rtx| VfsCommand::UpdateMappings {
            generation,
            mappings: list,
            reply: rtx,
        })?;
        Ok(())
    }

    /// 非阻塞提交映射重建任务：新请求会取代尚未完成的旧请求（旧请求在条目之间安全取消）。
    pub fn update_mappings_async(
        &self,
        mappings: &[VfsMapping],
    ) -> Result<mpsc::Receiver<Result<MappingUpdateOutcome, VfsError>>, VfsError> {
        let list = mappings.to_vec();
        let generation = self.coordinator.begin();
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.tx
            .send(VfsCommand::UpdateMappings {
                generation,
                mappings: list,
                reply: rtx,
            })
            .map_err(|_| VfsError("VFS 工作线程已退出".into()))?;
        Ok(rrx)
    }

    /// 非阻塞提交增量映射（用于自定义输出模组启动/退出恢复），由调用方轮询完成结果。
    pub fn link_mappings_async(
        &self,
        mappings: &[VfsMapping],
    ) -> Result<mpsc::Receiver<Result<(), VfsError>>, VfsError> {
        let list = mappings.to_vec();
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.tx
            .send(VfsCommand::LinkMappings(list, rtx))
            .map_err(|_| VfsError("VFS 工作线程已退出".into()))?;
        Ok(rrx)
    }

    pub fn force_load(&self, process_name: &str, library_path: &Path) -> Result<(), VfsError> {
        let process = process_name.to_string();
        let lib = library_path.to_path_buf();
        self.call(|rtx| VfsCommand::ForceLoad(process, lib, rtx))
    }

    pub fn clear_force_loads(&self) -> Result<(), VfsError> {
        self.call(VfsCommand::ClearForceLoads)
    }

    pub fn spawn(&self, req: SpawnRequest) -> Result<SpawnedProcess, VfsError> {
        self.call(|rtx| VfsCommand::Spawn(req, rtx))
    }

    /// 非阻塞提交进程创建命令，由调用方轮询返回通道；工作线程仍保持串行执行。
    pub fn spawn_async(
        &self,
        req: SpawnRequest,
    ) -> Result<mpsc::Receiver<Result<SpawnedProcess, VfsError>>, VfsError> {
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.tx
            .send(VfsCommand::Spawn(req, rtx))
            .map_err(|_| VfsError("VFS 工作线程已退出".into()))?;
        Ok(rrx)
    }

    pub fn diagnostics(&self) -> Result<VfsDiagnostics, VfsError> {
        self.call(VfsCommand::Diagnostics)
    }

    /// 尽力优雅关闭：最多等待很短时间让工作线程收尾，超时则分离线程，绝不阻塞退出。
    pub fn shutdown(&mut self) {
        if let Some(join) = self.join.take() {
            let (rtx, rrx) = mpsc::sync_channel(1);
            let acknowledged = if self.tx.send(VfsCommand::Shutdown(rtx)).is_ok() {
                rrx.recv_timeout(Duration::from_millis(120)).is_ok()
            } else {
                false
            };
            if acknowledged {
                // 已确认收尾完成，工作线程正在返回，join 不会阻塞。
                let _ = join.join();
            } else {
                // 线程正忙或已退出：分离句柄，由进程退出时回收，界面关闭不再等待。
                drop(join);
            }
        }
    }
}

impl Drop for VfsWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker_main(config: VfsConfig, rx: Receiver<VfsCommand>, coordinator: Arc<UpdateCoordinator>) {
    let mut session: Option<RuntimeSession> = None;
    let diagnostics_before_session = |config: &VfsConfig, instance_name: &str| -> VfsDiagnostics {
        VfsDiagnostics {
            session_active: false,
            instance_name: instance_name.to_string(),
            dll_path: config.dll_path.clone(),
            log_path: None,
            total_lines: 0,
            log_bytes: 0,
            log_write_stopped: false,
            hooks: Vec::new(),
            suspect_count: 0,
            recent_lines: Vec::new(),
            warnings: Vec::new(),
            last_compat: None,
        }
    };
    let mut pre_warnings: Vec<String> = Vec::new();
    let fallback_instance = config.instance_name.clone().unwrap_or_else(|| {
        format!("{DEFAULT_INSTANCE_PREFIX}{}", unsafe { ffi::GetCurrentProcessId() })
    });

    loop {
        let cmd = match rx.recv_timeout(Duration::from_millis(WORKER_IDLE_DRAIN_MS)) {
            Ok(cmd) => Some(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if let Some(s) = session.as_mut() {
            s.drain_logs();
        }
        let Some(cmd) = cmd else { continue };

        match cmd {
            VfsCommand::UpdateMappings {
                generation,
                mappings,
                reply,
            } => {
                if !coordinator.is_latest(generation) {
                    let _ = reply.send(Ok(MappingUpdateOutcome::Superseded));
                    continue;
                }
                let cancel_coord = Arc::clone(&coordinator);
                let res = ensure_session(&mut session, &config, &mut pre_warnings).and_then(|s| {
                    s.update_mappings_cancellable(&mappings, || {
                        !cancel_coord.is_latest(generation)
                    })
                });
                let _ = reply.send(res);
            }
            VfsCommand::LinkMappings(mappings, reply) => {
                let res = ensure_session(&mut session, &config, &mut pre_warnings)
                    .and_then(|s| s.apply_mappings(&mappings));
                let _ = reply.send(res);
            }
            VfsCommand::ForceLoad(process, lib, reply) => {
                let res = ensure_session(&mut session, &config, &mut pre_warnings)
                    .and_then(|s| s.force_load(&process, &lib));
                let _ = reply.send(res);
            }
            VfsCommand::ClearForceLoads(reply) => {
                let res = ensure_session(&mut session, &config, &mut pre_warnings).map(|s| {
                    s.clear_force_loads();
                });
                let _ = reply.send(res);
            }
            VfsCommand::Spawn(req, reply) => {
                let res = ensure_session(&mut session, &config, &mut pre_warnings)
                    .and_then(|s| s.spawn(&req));
                let _ = reply.send(res);
            }
            VfsCommand::Diagnostics(reply) => {
                let res = match session.as_mut() {
                    Some(s) => Ok(s.diagnostics()),
                    None => Ok(diagnostics_before_session(&config, &fallback_instance)),
                };
                let _ = reply.send(res);
            }
            VfsCommand::Shutdown(reply) => {
                if let Some(mut s) = session.take() {
                    s.drain_logs();
                    s.log.finish_pending();
                }
                let _ = reply.send(());
                break;
            }
        }
    }
    if let Some(mut s) = session.take() {
        s.drain_logs();
        s.log.finish_pending();
    }
}

fn ensure_session<'a>(
    slot: &'a mut Option<RuntimeSession>,
    config: &VfsConfig,
    warnings: &mut Vec<String>,
) -> Result<&'a mut RuntimeSession, VfsError> {
    if slot.is_none() {
        let session = RuntimeSession::start(config)?;
        warnings.clear();
        *slot = Some(session);
    }
    Ok(slot.as_mut().expect("session just inserted"))
}

// 供测试/诊断引用的默认上限常量，确保文档与实现一致。
pub const RECENT_LINE_CAP: usize = logging::RECENT_LINE_CAP;
pub const HOOK_CAP: usize = logging::HOOK_CAP;
pub const LOG_FILE_CAP: u64 = logging::LOG_FILE_CAP;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::SUSPICIOUS_HOOK_ADDRESS;

    #[test]
    fn command_line_quotes_exe_with_spaces_and_keeps_args() {
        let cmd = build_command_line(Path::new(r"C:\Program Files\Skyrim\skse64_loader.exe"), "-a 1");
        assert_eq!(cmd, r#""C:\Program Files\Skyrim\skse64_loader.exe" -a 1"#);
        let simple = build_command_line(Path::new(r"C:\Windows\cmd.exe"), "  ");
        assert_eq!(simple, r"C:\Windows\cmd.exe");
    }

    #[test]
    fn default_dll_search_supports_installed_and_dev_layouts() {
        let tmp = std::env::temp_dir().join(format!(
            "mossc-vfs-dll-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let installed = tmp.join("installed");
        let installed_dll = installed.join(INSTALLED_DLL_RELATIVE_PATH);
        std::fs::create_dir_all(installed_dll.parent().unwrap()).unwrap();
        std::fs::write(&installed_dll, b"dll").unwrap();
        assert_eq!(
            find_dll_in_bases(&[tmp.join("missing"), installed.clone()]),
            Some(installed_dll)
        );

        let dev = tmp.join("dev");
        let dev_dll = dev.join(DLL_RELATIVE_PATH);
        std::fs::create_dir_all(dev_dll.parent().unwrap()).unwrap();
        std::fs::write(&dev_dll, b"dll").unwrap();
        assert_eq!(find_dll_in_bases(&[dev]), Some(dev_dll));
        assert_eq!(find_dll_in_bases(&[tmp.join("missing")]), None);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn usvfs_log_level_defaults_to_info_and_supports_debug_override() {
        assert_eq!(parse_usvfs_log_level(None), 1);
        assert_eq!(parse_usvfs_log_level(Some("")), 1);
        assert_eq!(parse_usvfs_log_level(Some("info")), 1);
        assert_eq!(parse_usvfs_log_level(Some("debug")), 0);
        assert_eq!(parse_usvfs_log_level(Some("DEBUG")), 0);
        assert_eq!(parse_usvfs_log_level(Some("warning")), 2);
        assert_eq!(parse_usvfs_log_level(Some("error")), 3);
        assert_eq!(parse_usvfs_log_level(Some("unknown")), 1);
    }

    #[test]
    fn mapping_constructors_keep_flags() {
        let m = VfsMapping::directory(r"D:\mods\A", r"D:\game\Data", 12);
        assert_eq!(
            m,
            VfsMapping::Directory {
                source: PathBuf::from(r"D:\mods\A"),
                destination: PathBuf::from(r"D:\game\Data"),
                flags: 12,
            }
        );
        let f = VfsMapping::file(r"D:\p\plugins.txt", r"C:\x\plugins.txt", 0);
        assert!(matches!(f, VfsMapping::File { flags: 0, .. }));
    }

    #[test]
    fn diagnostics_before_session_does_not_load_dll() {
        let cfg = VfsConfig::new(None).with_dll(r"Z:\definitely-missing\usvfs_x64.dll");
        let mut worker = VfsWorker::new(cfg).unwrap();
        let diag = worker.diagnostics().unwrap();
        assert!(!diag.session_active);
        assert!(diag.instance_name.starts_with(DEFAULT_INSTANCE_PREFIX));
        assert_eq!(diag.total_lines, 0);
        assert!(diag.warnings.is_empty());
        assert!(diag.format_report().contains("VFS 会话：未建立"));
        worker.shutdown();
    }

    #[test]
    fn missing_dll_reports_clear_chinese_error() {
        let cfg = VfsConfig::new(None).with_dll(r"Z:\definitely-missing\usvfs_x64.dll");
        let mut worker = VfsWorker::new(cfg).unwrap();
        let err = worker.update_mappings(&[]).unwrap_err();
        assert!(err.0.contains("USVFS DLL 不存在"), "err={err}");
        assert!(err.0.contains("MOSSC_USVFS_DLL"));
        let diag = worker.diagnostics().unwrap();
        assert!(!diag.session_active);
        worker.shutdown();
    }

    #[test]
    fn async_update_reports_error_through_receiver_without_blocking() {
        let cfg = VfsConfig::new(None).with_dll(r"Z:\definitely-missing\usvfs_x64.dll");
        let mut worker = VfsWorker::new(cfg).unwrap();
        let rx = worker.update_mappings_async(&[]).unwrap();
        let err = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("后台任务应在限定时间内返回结果")
            .unwrap_err();
        assert!(err.0.contains("USVFS DLL 不存在"), "err={err}");
        worker.shutdown();
    }

    #[test]
    fn cancellable_apply_stops_between_mappings_and_reports_superseded() {
        let mappings = vec![
            VfsMapping::directory("C:/a", "C:/Data/a", 0),
            VfsMapping::directory("C:/b", "C:/Data/b", 0),
            VfsMapping::directory("C:/c", "C:/Data/c", 0),
        ];
        let applied = std::cell::Cell::new(0usize);
        let outcome = apply_mappings_until_cancelled(
            &mappings,
            |_| {
                applied.set(applied.get() + 1);
                Ok(())
            },
            || applied.get() >= 1,
        )
        .unwrap();
        assert_eq!(outcome, MappingUpdateOutcome::Superseded);
        assert_eq!(applied.get(), 1, "取消后不应继续应用剩余映射");

        let mut applied = 0usize;
        let outcome = apply_mappings_until_cancelled(
            &mappings,
            |_| {
                applied += 1;
                Ok(())
            },
            || false,
        )
        .unwrap();
        assert_eq!(outcome, MappingUpdateOutcome::Applied);
        assert_eq!(applied, mappings.len());
    }

    #[test]
    fn diagnostics_report_formats_hooks_and_suspicious_count() {
        let diag = VfsDiagnostics {
            session_active: true,
            instance_name: "mossc_123".into(),
            dll_path: PathBuf::from(r"D:\usvfs_x64.dll"),
            log_path: Some(PathBuf::from(r"D:\logs\usvfs-session.log")),
            total_lines: 2,
            log_bytes: 128,
            log_write_stopped: false,
            hooks: vec![HookDiagnostic {
                address: SUSPICIOUS_HOOK_ADDRESS,
                raw_address: "5541544157535540".into(),
                module: "evil.dll".into(),
                suspicious: true,
            }],
            suspect_count: 1,
            recent_lines: vec!["line1".into(), "existing hook to 5541544157535540 in evil.dll".into()],
            warnings: vec!["warn".into()],
            last_compat: Some(CompatStatus::Applied),
        };
        let text = diag.format_report();
        assert!(text.contains("VFS 会话：已建立"));
        assert!(text.contains("钩子诊断：1 条（可疑地址 1 条）"));
        assert!(text.contains("最近一次兼容状态："));
        assert!(text.contains("警告（1 条）"));
    }
}