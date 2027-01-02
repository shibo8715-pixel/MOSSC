//! MOSSC 应用服务层（`mossc-app`）。
//!
//! 约束：
//! - 纯 Rust，不依赖 GPUI Kit；
//! - 拥有 `AppService`、全部命令/事件、会话级缓存、写盘门闸、`AppState` 只读快照、
//!   后台任务队列与增量索引、双阶段状态机（Editing / Running）；
//! - 写操作经过运行中门闸：游戏/工具进程存活时拒绝修改类命令并返回中文错误。

pub use mossc_core::VERSION as CORE_VERSION;
pub use mossc_vfs::VERSION as VFS_VERSION;

/// 工程版本号（继承自 workspace `Cargo.toml`）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod agent;
pub mod agent_discovery;
pub mod checks;
pub mod diag_package;
pub mod download;
pub mod download_sources;
mod exe_icon;
pub mod extensions;
pub mod game_version;
pub mod install;
pub mod index;
pub mod launch;
pub mod loot;
pub mod mo2_compat;
pub mod mo2_import;
mod platform;
pub mod model;
pub mod modlist_export;
pub mod nxm;
pub mod prefix_core;
pub mod service;
mod sevenz;
pub mod settings;
pub mod statement;
pub mod tasks;
mod time_util;
mod zip_extract;
mod zip_store;

pub use launch::{
    compute_incremental_custom_overwrite, decode_exit_code, finish_message,
    incremental_custom_overwrite_for_plan, is_benign_exit_code, preview_from_plan,
    vfs_mappings_for_plan, IncrementalCustomOverwrite, IncrementalPlanComputation, LaunchMonitor,
    LaunchPreview, OutputTreeSnapshot,
};
pub use model::{
    AgentChoice, AgentKind, AgentLinkStatus, AppCommand, AppError, AppEvent, AppState, ArchiveRow, CheckCategory,
    CheckGroup, CheckIssue, HealthReport, DEFAULT_AGENT_NAME, health_warning_key, other_warning_key,
    GENERIC_AGENT_CHOICE_ID,
    DownloadInfoData, DownloadMeta,
    DownloadPhase, DownloadTaskData, DataPreviewData, DataPreviewKind, ExecutableEditorData, ExecutableInfo, ExplorerEntry,
    ExplorerPickerData, ExplorerPlace, ExplorerTarget, ExtensionKind, FileRow,
    InstallGroupData, InstallMode, InstallOptionData, InstallPreviewData, InstallProgressData,
    TaskProgressData, TaskProgressKind,
    InstallStepData, InstanceEntryData, InstanceFolderKind, InstanceManagerData, LanguagePackageInfo, ModInfoData,
    ModKind, ModRow, ModUpdateCheckSummary, ModVersionStatus,
    NexusLinkStatus, OrderBackupItem, OrderBackupKind, OrderBackupListData, ProfileEntryData, GameIniEditorData, GameIniFile, ProfileManagerData, SaveInfoData,
    Phase, PickerPurpose, PluginRow, ProfileStats, SettingsData, ThemePackageInfo, ToolPluginInfo,
    HistoryEntryState, HistoryEntryView,
    VirtualDataNode, VirtualDataTree, is_critical_failure_message, is_fatal_exit_code,
    safe_mode_allows,
};
pub use service::{
    default_documents_dir, env_dir, find_instance_ini, format_size, list_subdirs, versions_match,
    AppService,
};
pub use settings::{default_data_root, LauncherSettings};
pub use tasks::{CancelToken, QueuedTask, TaskKind, TaskQueue, TaskQueueStats};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_defaults_to_editing() {
        assert_eq!(Phase::default(), Phase::Editing);
        assert_ne!(Phase::Editing, Phase::Running);
    }
}