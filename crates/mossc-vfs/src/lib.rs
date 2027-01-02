//! MOSSC 虚拟文件系统封装层。
//!
//! * 本 crate 是工作区中**唯一允许 `unsafe` 的地方**（FFI、注入、原生补丁 blob）；
//! * 通过动态加载工程自有的 Parallel USVFS 1.1.0 Portable `usvfs_x64.dll`，在进程内独占线程中维护一个 VFS 会话；
//! * 对 x64 目标提供 `patch` 模块（围绕 Parallel USVFS 的单一运行期兼容层：静态修复 DLL 副本，无内存 detour 回退）；
//! * 提供日志排空/钩子诊断，以及无害隐藏 `cmd.exe` 集成探测。
//!
//! 业务/界面层不直接接触本 crate 的 FFI；由 `mossc-app` 转换 `LaunchPlan` 调用 `VfsWorker`。

#![allow(unsafe_op_in_unsafe_fn)]

/// crate 版本号（继承自 workspace `Cargo.toml`）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

mod ffi;
pub mod fastfs;
pub mod logging;
pub mod patch;
pub mod probe;
pub mod process_control;
pub mod process_tree;
pub mod recycle;
pub mod registry;
pub mod worker;

pub use patch::CompatStatus;
pub use process_control::{resume_process, suspend_process, system_language_hint};
pub use process_tree::ProcessTreeTracker;
pub use fastfs::{
    copy_tree_fast, directory_usage_fast, io_threads, list_dir_fast, move_no_replace, remove_tree_fast,
    walk_tree, walk_tree_limited,
};
pub use recycle::{recycle_path, recycle_paths};
pub use worker::{
    build_command_line, default_dll_path, MappingUpdateOutcome, SpawnRequest, SpawnedProcess,
    VfsConfig, VfsDiagnostics, VfsError, VfsMapping, VfsWorker, WaitOutcome,
};