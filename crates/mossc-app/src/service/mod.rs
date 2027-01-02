//! 应用服务层：加载上下文、维护会话缓存、分发全部 `AppCommand`、双阶段状态机与 M6 运维命令。
//!
//! 设计要点：
//! - 纯 Rust，不依赖 GPUI；`handle_command` 同步返回 `Vec<AppEvent>`，便于无 UI 全流程测试；
//! - 所有写盘均经 `mossc_core::atomic::AtomicStore`（`.autosave` 快照 + 原子替换，内容相同跳过）；
//! - 编辑态（`Phase::Editing`）允许命令；运行态（`Phase::Running`）拒绝一切写操作/切换/刷新，
//!   仅允许启动诊断、加载编辑框等只读命令以及 `LaunchFinished` 解除锁定；
//! - 冲突/插件索引按层扫描缓存、冲突目录、插件视图缓存增量维护（见 [`crate::index`]）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::hash::{BuildHasherDefault, Hasher};
use std::io::{self, Read, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use mossc_core::atomic::{AtomicStore, UtcDateTime};
use mossc_core::bsa::{pack_directory, BsaArchive};
use mossc_core::conflict::{ConflictCatalog, ConflictLayer, ConflictReport};
use crate::index::scan_layer_fast;
use mossc_core::instance::{
    normalize_windows_path_str, ExecutableEdit, ExecutableEntry, InstanceConfig, InstanceEditError,
    InstanceFile, INSTANCE_INI_FILE, LEGACY_INSTANCE_INI_FILE,
};
use mossc_core::launch::{build_launch_plan, LaunchContext, LaunchPlan};
use mossc_core::meta::{MetaEdit, MetaIni};
use mossc_core::modlist::{EntryKind, ModList, ModListEntry, ModState};
use mossc_core::plugin_header::PluginHeader;
use mossc_core::plugin_list::{
    discover_plugin_files, parse_skyrim_ccc, toggle_plugin, LoadOrder, PluginExt, PluginEntry,
    PluginList, PluginListStats,
};
use mossc_core::plugins::PluginsTxt;
use mossc_core::profile::ProfileSettingsFile;
use mossc_core::save::{parse_ess_file, rgba_to_bmp};
use mossc_vfs::{MappingUpdateOutcome, SpawnRequest, VfsConfig, VfsError, VfsMapping, VfsWorker};

use crate::agent::{self, AgentBridge, AgentMessage, AGENT_PROTOCOL_VERSION};
use crate::agent_discovery::AgentLaunch;
use crate::download::DownloadHandle;
use crate::extensions;
use crate::index::{
    catalog_covers, catalog_from_cached_layers, catalog_from_cached_layers_with_warnings,
    directory_usage, ensure_mod_dir_exists,
    ensure_top_level_scans, hash_bytes, AppCaches, CachedPluginView, CachedVirtualData,
    ExtensionCaches, MetaCacheEntry,
    PluginViewKey, MAX_SCAN_THREADS,
};
use crate::install::{
    cleanup_staging_async, install_prepared_with_progress, prepare_archive, prepare_folder,
    preview_to_data, sanitize_mod_name, toggle_fomod_option, InstalledMod, PreparedInstall,
};
use crate::launch::{decode_exit_code, finish_message, is_benign_exit_code, LaunchMonitor};
use crate::loot::DirtyInfo;
use crate::mo2_compat::Mo2CompatShim;
use crate::model::{
    safe_mode_allows, AgentKind, AgentLinkStatus, AppCommand, AppError, AppEvent, AppState, ArchiveRow,
    HealthReport, DataPreviewData, DataPreviewKind, DownloadInfoData, DownloadMeta, DownloadPhase, DownloadTaskData, ExecutableEditorData,
    ExecutableInfo, ExplorerEntry, ExplorerPickerData, ExplorerPlace, ExplorerTarget,
    ExtensionKind, FileRow, InstallMode, InstallProgressData, TaskProgressData, TaskProgressKind, InstanceEntryData,
    InstanceFolderKind, InstanceManagerData, LanguagePackageInfo, ModInfoData, ModKind, ModRow, ModVersionStatus,
    NexusLinkStatus, Phase, PickerPurpose, PluginRow, ProfileEntryData,
    ProfileManagerData, ProfileStats, SaveInfoData, SettingsData, ThemePackageInfo,
    ToolPluginInfo, VirtualDataNode, VirtualDataTree, DEFAULT_AGENT_NAME,
    GENERIC_AGENT_CHOICE_ID,
};
use crate::nxm;
use crate::settings::LauncherSettings;
use crate::tasks::{QueuedTask, TaskKind, TaskQueue};

/// 首屏加载后在后台线程一次性构建的重型索引结果（冲突目录/报告 + 虚拟 Data 树）。
pub(super) struct PreparedScan {
    dir_scans: HashMap<PathBuf, Arc<Vec<String>>>,
    catalog: ConflictCatalog,
    members: Vec<(String, PathBuf)>,
    warnings: Vec<String>,
    report: ConflictReport,
    report_key: Vec<String>,
    game_plugins: BTreeMap<String, PathBuf>,
    game_data_files: Arc<Vec<String>>,
    overwrite_usage: (usize, u64),
    virtual_data: CachedVirtualData,
    dirty_plugins: HashMap<String, crate::loot::DirtyInfo>,
    /// 后台首次索引耗时（毫秒，由线程计时后回填；只统计目录扫描/冲突索引本身）。
    elapsed_ms: f64,
}

/// 后台卸载线程完成后交回主线程提交的结果。
pub(super) struct UninstallDone {
    pub modlist: ModList,
    pub removed_names: Vec<String>,
    pub removed_dirs: Vec<PathBuf>,
    pub removed_plugins: Vec<String>,
    pub skipped: usize,
    /// true = 批量卸载，false = 单个卸载。
    pub batch: bool,
}

enum BackgroundOutcome {
    Prepared(Result<PreparedInstall, String>),
    Installed(Result<InstalledMod, String>),
    /// 安装线程更新进度（非终态：后台任务保留，直到收到 Installed）。
    InstallProgress(InstallProgressData),
    /// 后台卸载线程进度（非终态：直到收到 Uninstalled）。
    UninstallProgress(TaskProgressData),
    /// 后台卸载终态结果。
    Uninstalled(Result<UninstallDone, String>),
    /// 启动后台扫描完成（冲突索引 + 虚拟 Data 树）。
    ScanPrepared(Result<PreparedScan, String>),
    /// 切换模组后的虚拟 Data 树后台重建完成。
    VirtualDataReady {
        key: Vec<String>,
        tree: Arc<VirtualDataTree>,
        archives: Vec<ArchiveRow>,
    },
    /// 虚拟 Data 树后台重建异常结束（用于解除 in-flight 状态，避免后续切换永久不再重建）。
    VirtualDataFailed(String),
    /// N 网 API 连通性检测结束（Ok = 已连通 / Err 原因）。
    NexusChecked(Result<(), String>),
    /// 更新检查进度（非终态）。
    ModUpdateProgress(String),
    /// 单个模组版本查询成功（非终态；轻量更新界面版本状态）。
    ModUpdateItem { name: String, latest: String },
    /// 单个模组检查完成（Ok = (名称, 最新版本) / Err 原因）。
    ModUpdateChecked(Result<(String, String), String>),
    /// 批量检查完成（摘要）。
    ModUpdatesChecked {
        result: Result<crate::model::ModUpdateCheckSummary, String>,
    },
}

struct BackgroundJob {
    kind: TaskKind,
    task: QueuedTask,
    rx: Receiver<BackgroundOutcome>,
}

/// 下载运行时：活动任务、排队队列、失败提示与本次运行期下载来源。
#[derive(Default)]
pub(super) struct DownloadRuntime {
    /// 正在运行的 N 网下载任务（后台线程 + 进度快照）。
    pub(super) jobs: Vec<DownloadHandle>,
    /// 已失败/已取消的下载任务展示行（等待用户关闭）。
    pub(super) finished_tasks: Vec<DownloadTaskData>,
    pub(super) next_id: u64,
    /// 批量下载队列（超过并发上限时等待空槽）。
    pub(super) queue: std::collections::VecDeque<(u64, crate::nxm::NxmLink)>,
    /// 任务 id → 原始 nxm 链接（用于失败/取消后的“重试下载”）。
    pub(super) links: BTreeMap<u64, crate::nxm::NxmLink>,
    /// 本次运行期已下载未安装项的来源信息（小写文件名 → 来源）；安装时写入模组 `meta.ini`。
    pub(super) sources: BTreeMap<String, DownloadMeta>,
}

/// 扫描与索引运行时：首屏后台索引、虚拟 Data 异步重建与首次扫描耗时。
#[derive(Default)]
pub(super) struct ScanRuntime {
    /// 轻量启动模式下，重型索引正在后台线程构建；完成后才计算冲突与虚拟 Data 树。
    pub(super) pending: bool,
    /// GUI 延迟模式下，切换模组后的虚拟 Data 树改为后台增量重建（保持交互流畅）。
    pub(super) virtual_async: bool,
    /// 是否有虚拟 Data 树后台重建任务在运行。
    pub(super) virtual_job_inflight: bool,
    /// 后台首次索引耗时（毫秒），供侧栏“扫描耗时”显示。
    pub(super) elapsed_ms: Option<f64>,
}

/// 本地 Agent 控制通道运行时。
pub(super) struct AgentRuntime {
    /// 本地 Agent 控制通道（仅绑定 127.0.0.1；GUI 启动时创建）。
    pub(super) bridge: Option<AgentBridge>,
    /// Agent 显示名称（hello 后可被客户端上报名称替换）。
    pub(super) name: String,
    /// Agent 通道连接状态（Disabled / Waiting / Connected(名称)）。
    pub(super) link_status: AgentLinkStatus,
    /// 当前已鉴权的 Agent 连接（conn_id → 名称）。
    pub(super) clients: HashMap<u64, String>,
    /// 已成功完成 hello 的 Agent 名称：TCP 断开后仍保留接入状态，直到重新连接新 Agent 或关闭软件。
    pub(super) linked_agent: Option<String>,
    /// Agent 协议数据版本号：每次执行 Agent 命令或批量操作后递增，供外部 Agent 判断状态是否变化。
    pub(super) revision: u64,
    /// 应用状态写入版本号：每次 `state_mut()` 递增，用于失效 snapshot 缓存（后台任务/UI 操作也会推进）。
    pub(super) state_version: u64,
    /// snapshot 响应缓存：(revision, state_version, 已序列化 JSON)。
    pub(super) snapshot_cache: Option<(u64, u64, String)>,
}

/// 安全模式运行时：故障开关、原因与已挂起的受管进程。
#[derive(Default)]
pub(super) struct SafeModeRuntime {
    pub(super) enabled: bool,
    pub(super) reason: String,
    /// 安全模式中已挂起的受管进程 PID（退出安全模式时恢复）。
    pub(super) suspended_pids: Vec<u32>,
}

/// 应用服务：拥有全部会话状态与缓存。
///
/// `manager_root` 是管理器自身的全局数据目录（instance/ 实例登记、cache 等）；
/// `app_root` 是软件本体安装根目录（`themes/`、`languages/`、`plugins/` 扩展目录与
/// 统一的 `logs/` 日志目录都位于这里）；
/// `root` 是当前实例的数据目录（mods / profiles / overwrite / downloads 等），
/// 每个实例可绑定不同的数据目录，切换实例时数据目录与软件本体解耦。
pub struct AppService {
    root: PathBuf,
    manager_root: PathBuf,
    /// `settings.toml` 所在目录：安装版为软件本体根目录，旧版/测试数据根与数据同目录。
    settings_root: PathBuf,
    app_root: PathBuf,
    settings: LauncherSettings,
    caches: AppCaches,
    phase: Phase,
    profile_name: String,
    profile_dir: PathBuf,
    instance_ini: PathBuf,
    game_config_dir: PathBuf,
    mods_dir: PathBuf,
    overwrite_dir: PathBuf,
    game_dir: PathBuf,
    local_appdata_dir: PathBuf,
    documents_dir: PathBuf,
    profiles: Vec<String>,
    instance_file: InstanceFile,
    instance: InstanceConfig,
    modlist: ModList,
    plugins_txt: PluginsTxt,
    loadorder: LoadOrder,
    profile_file: ProfileSettingsFile,
    profile_settings: mossc_core::profile::ProfileSettings,
    ccc: Vec<String>,
    collapsed: HashSet<String>,
    pending_launch: Option<LaunchPlan>,
    /// 正在准备启动的非阻塞状态机（映射/兼容占位/进程创建）；Some 时界面处于“准备启动”锁定态。
    preparing_launch: Option<PreparingLaunch>,
    /// 最近一次启动分段耗时（诊断面板展示）。
    last_launch_timing: Option<LaunchTiming>,
    /// 最近一次受管程序退出结果（诊断区分真实退出码与监视失败）。
    last_launch_exit: Option<LaunchExitRecord>,
    /// VFS 运行态：工作线程、当前会话基础映射与增量恢复列表。
    vfs: VfsRuntime,
    /// 是否为真实 GUI 主入口会话（用于启用 MO2 兼容占位等仅 GUI 行为；测试/CLI 为 false）。
    gui_session: bool,
    /// 兼容占位进程（名为 ModOrganizer.exe，仅真实 GUI 启动游戏时创建），驻留到管理器退出。
    mo2_compat: Mo2CompatShim,
    monitor: Option<LaunchMonitor>,
    running_pid: Option<u32>,
    running_title: Option<String>,
    /// 当前只读状态快照；与事件、界面共享同一份 `Arc`，修改时按需写时复制。
    state: Arc<AppState>,
    task_queue: TaskQueue,
    load_warnings: Vec<String>,
    background: Vec<BackgroundJob>,
    pending_install: Option<PreparedInstall>,
    /// 正在运行的模组更新检查/更新任务是否进行中，及取消令牌。
    mod_update_running: bool,
    /// LOOT masterlist/userlist 中记录的脏插件（小写插件名 → ITM/UDR/NAV）。
    dirty_plugins: HashMap<String, DirtyInfo>,
    /// 下载运行时（任务、队列、失败提示与来源元数据）。
    downloads: DownloadRuntime,
    /// 扫描与索引运行时（首屏后台索引、虚拟 Data 异步重建、扫描耗时）。
    scan: ScanRuntime,
    /// 侧栏 N 网“链接状态”检测状态。
    nexus_link_status: NexusLinkStatus,
    /// 安全模式运行时（故障开关、原因与挂起进程）。
    safe: SafeModeRuntime,
    /// 通过“执行插件”启动且可能仍在运行的插件进程 PID。
    plugin_pids: Vec<u32>,
    /// 本地 Agent 控制通道运行时。
    agent: AgentRuntime,
    /// 最近状态/错误消息（供 Agent diagnostics 查看报错上下文，最多保留 120 条）。
    recent_messages: Vec<String>,
    /// 当前游戏可执行文件版本（读取 SkyrimSE.exe 资源版本；无法识别时为 None）。
    game_version: Option<String>,
    /// 操作记录（撤销 / 重做栈，最多保留 3 步）。
    history: history::OperationHistory,
}

impl std::fmt::Debug for AppService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppService")
            .field("root", &self.root)
            .field("manager_root", &self.manager_root)
            .field("settings_root", &self.settings_root)
            .field("app_root", &self.app_root)
            .field("profile_name", &self.profile_name)
            .field("phase", &self.phase)
            .field("launch_preparing", &self.preparing_launch.is_some())
            .field("mods", &self.modlist.len())
            .field("plugins", &self.state.plugins.len())
            .finish()
    }
}

mod agent_bridge;
mod agent_fs;
mod archive;
mod background;
mod data;
mod diagnostics;
mod dispatch;
mod downloads;
mod file_tx;
mod helpers;
mod history;
mod install_ops;
mod launch;
mod mods;
mod plugins;
mod profiles;
mod saves;
mod settings;
mod updates;
mod state;
mod state_build;
mod vfs;

#[cfg(test)]
mod tests;

use helpers::*;
use launch::{LaunchExitRecord, LaunchTiming, PreparingLaunch};
use state::{build_prepared_scan, build_virtual_data_result};
use vfs::{LaunchMappingTask, MappingTaskPoll, VfsRuntime};

pub use helpers::{
    default_documents_dir, env_dir, find_instance_ini, format_size, list_subdirs, mod_version_is_outdated,
    versions_match,
};

impl AppService {
    /// 以数据根打开服务（只读加载，同步完成全部索引；供 CLI 与测试使用）。
    /// 设置文件仍从该数据根读取（旧版布局）；安装版新布局通过 `open_default_deferred` 打开。
    pub fn open(data_root: impl Into<PathBuf>) -> Result<Self, AppError> {
        let root = data_root.into();
        let settings = LauncherSettings::load(&root)?;
        Self::load(root, settings, HashSet::new())
    }

    /// 以数据根快速打开（供真实 GUI 使用）：先返回仅含模组列表/插件/下载/存档等轻量数据的首屏状态，
    /// 冲突索引与虚拟 Data 树在后台线程构建完成后通过事件增量更新，避免启动时卡住首帧。
    pub fn open_deferred(data_root: impl Into<PathBuf>) -> Result<Self, AppError> {
        let root = data_root.into();
        let settings = LauncherSettings::load(&root)?;
        Self::load_with_deferred(root, settings, HashSet::new(), true)
    }

    /// 以默认布局快速打开（GUI 真启动路径）：安装版数据根为 `<软件根>/data/`，
    /// 设置文件位于 `<软件根>/settings.toml`；旧版便携数据根继续兼容。
    pub fn open_default_deferred() -> Result<Self, AppError> {
        let data_root = crate::settings::default_data_root();
        if !data_root.is_dir() {
            fs::create_dir_all(&data_root)
                .map_err(|e| AppError(format!("无法创建数据目录 {}：{e}", data_root.display())))?;
        }
        let settings_root = crate::settings::settings_root_for_data_root(&data_root);
        let settings = LauncherSettings::load(&settings_root)?;
        let mut svc = Self::load_with_deferred_roots(
            data_root,
            settings_root,
            settings,
            HashSet::new(),
            true,
        )?;
        // 本地 Agent 控制通道必须由用户手动连接后开启；启动时不监听端口、不写端点文件。
        // 已配置 N 网 API Key 时自动检测一次连接状态，无需用户先到设置里手动点“检测连接”。
        if !svc.settings.nexus_api_key.trim().is_empty() {
            svc.start_nexus_link_check();
        }
        svc.gui_session = true;
        if !svc.settings.nexus_api_key.trim().is_empty() {
            svc.start_nexus_link_check();
        }
        // 真实 GUI 会话：启用 MO2 兼容占位的后台预置（仅复制文件，不启动进程）。
        svc.gui_session = true;
        // 后台预置 MO2 兼容占位程序副本（只复制文件，不启动进程），避免首次点击运行现拷 30MB。
        let data_root = svc.root.clone();
        svc.mo2_compat.start_staging(&data_root);
        Ok(svc)
    }

    /// 会话级折叠/展开全部分组符（不写盘；启动默认折叠，保持界面清爽）。
    pub fn set_all_separators_collapsed_session(&mut self, collapsed: bool) {
        let keys: Vec<String> = self
            .modlist
            .entries()
            .iter()
            .filter(|e| e.kind == EntryKind::Separator)
            .map(|e| self.separator_key(&e.name))
            .collect();
        for key in keys {
            if collapsed {
                self.collapsed.insert(key);
            } else {
                self.collapsed.remove(&key);
            }
        }
        // 只更新已有状态快照中的分组符折叠标记，不重扫磁盘/重建列表，避免拖慢启动。
        for m in &mut self.state_mut().mods {
            if m.kind.is_separator() {
                m.collapsed = collapsed;
                m.kind = if collapsed {
                    ModKind::SeparatorCollapsed
                } else {
                    ModKind::SeparatorExpanded
                };
            }
        }
    }

    pub(super) fn load(
        root: PathBuf,
        settings: LauncherSettings,
        collapsed: HashSet<String>,
    ) -> Result<Self, AppError> {
        Self::load_with_deferred(root, settings, collapsed, false)
    }

    pub(super) fn load_with_deferred(
        root: PathBuf,
        settings: LauncherSettings,
        collapsed: HashSet<String>,
        deferred_scan: bool,
    ) -> Result<Self, AppError> {
        let settings_root = root.clone();
        Self::load_with_deferred_roots(root, settings_root, settings, collapsed, deferred_scan)
    }

    pub(super) fn load_with_deferred_roots(
        root: PathBuf,
        settings_root: PathBuf,
        mut settings: LauncherSettings,
        collapsed: HashSet<String>,
        deferred_scan: bool,
    ) -> Result<Self, AppError> {
        // 语言：启动时从软件本体安装根目录读取外部语言包并归一化设置值。
        // 默认/旧版内置值统一按“跟随系统”处理（不写盘，仅会话生效）。
        let app_root = extensions::resolve_app_root(&root);
        let installed_languages = extensions::load_languages(&app_root);
        settings.language =
            normalize_language_value(&settings.language, &installed_languages)
                .unwrap_or_else(|_| "auto".into());
        // 旧版 instances/<实例名>/ 数据目录已废弃：并入数据根同级目录后再解析实例。
        migrate_legacy_instances_dir(&root);
        let ctx = resolve_context(&root, &settings)?;
        let active_root = ctx.data_root.clone();
        let mut load_warnings: Vec<String> = Vec::new();
        if let Err(e) = migrate_stray_document_saves(&ctx.profile_dir) {
            load_warnings.push(format!("合并文档目录遗留存档失败：{e}"));
        }
        if let Err(e) = ensure_instance_game_config(
            &ctx.game_config_dir,
            &ctx.data_root,
            &ctx.profile_name,
            &ctx.profiles,
        ) {
            load_warnings.push(format!("整理实例游戏 INI 失败：{e}"));
        }
        // 日志统一放到管理器根目录（软件安装根）的 logs 下，不再写入数据目录；
        // 启动时兼容迁移旧版数据目录（含当前实例独立数据目录）中已有的 logs 文件夹。
        let logs_dir = app_root.join("logs");
        let _ = fs::create_dir_all(&logs_dir);
        let legacy_log_dirs = [root.join("logs"), active_root.join("logs")];
        if deferred_scan {
            // 旧日志目录迁移只涉及历史日志复制/清理，放到后台线程，避免首屏前同步扫描目录。
            let target = logs_dir.clone();
            let _ = std::thread::Builder::new()
                .name("mossc-legacy-logs".into())
                .spawn(move || {
                    for old in legacy_log_dirs {
                        crate::settings::migrate_legacy_logs(&old, &target);
                    }
                });
        } else {
            for old in &legacy_log_dirs {
                crate::settings::migrate_legacy_logs(old, &logs_dir);
            }
        }
        let modlist_path = ctx.profile_dir.join("modlist.txt");
        let modlist = match read_optional_file(&modlist_path, &mut load_warnings)? {
            Some(bytes) => ModList::parse(&bytes)
                .map_err(|e| AppError(format!("解析 modlist.txt 失败：{e}")))?,
            None => ModList::empty(),
        };
        let plugins_path = ctx.profile_dir.join("plugins.txt");
        let plugins_txt = match read_optional_file(&plugins_path, &mut load_warnings)? {
            Some(bytes) => PluginsTxt::parse(&bytes)
                .map_err(|e| AppError(format!("解析 plugins.txt 失败：{e}")))?,
            None => PluginsTxt::empty(),
        };
        let loadorder_path = ctx.profile_dir.join("loadorder.txt");
        let loadorder = match read_optional_file(&loadorder_path, &mut load_warnings)? {
            Some(bytes) => LoadOrder::parse(&bytes)
                .map_err(|e| AppError(format!("解析 loadorder.txt 失败：{e}")))?,
            None => LoadOrder::empty(),
        };
        let profile_settings_path = ctx.profile_dir.join("settings.ini");
        let profile_file = match read_optional_file(&profile_settings_path, &mut load_warnings)? {
            Some(bytes) => ProfileSettingsFile::parse(&bytes)
                .map_err(|e| AppError(format!("解析 profile settings.ini 失败：{e}")))?,
            None => ProfileSettingsFile::empty(),
        };
        let profile_settings = profile_file.settings();

        let ccc_path = ctx.game_dir.join("Skyrim.ccc");
        let ccc = match fs::read(&ccc_path) {
            Ok(bytes) => parse_skyrim_ccc(&String::from_utf8_lossy(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(AppError(format!("读取 Skyrim.ccc 失败：{e}"))),
        };

        // 游戏 Data 顶层插件清单只需一次顶层目录读取（很轻，且首屏插件/master 解析需要），
        // 保留同步；真正可能遍历数万文件的 Overwrite 统计交给后台索引线程。
        let game_plugins = discover_plugin_files(&[ctx.game_dir.join("Data")]);
        let overwrite_usage = if deferred_scan {
            (0usize, 0u64)
        } else {
            directory_usage(&ctx.overwrite_dir)
        };
        let caches = AppCaches {
            game_plugins,
            overwrite_usage,
            ..AppCaches::default()
        };
        // LOOT masterlist 较大（通常 1 MiB+）；延迟启动时交给后台索引，首屏先显示无脏标志的状态。
        let dirty_plugins = if deferred_scan {
            HashMap::new()
        } else {
            crate::loot::load_dirty_flags()
        };
        let state = shell_state(&ctx);
        let profile_name = ctx.profile_name.clone();
        // 上次异常退出可能遗留隐藏解压临时目录（可能有上万个文件）：只做目录快照，
        // 实际删除放到后台线程，避免大型暂存目录把首屏启动卡住。
        crate::install::cleanup_stale_work_dirs_async(
            &root.join("downloads"),
            Some(root.join("install_tmp")),
        );
        // 旧版额外来源缓存文件（download_meta.ini 及其 cache 迁移版）不再使用，启动时清理。
        for old in [
            root.join("download_meta.ini"),
            root.join("cache").join("download_meta.ini"),
        ] {
            if old.exists() {
                let _ = fs::remove_file(&old);
            }
            let autosave = AtomicStore::autosave_path(&old);
            if autosave.exists() {
                let _ = fs::remove_file(autosave);
            }
        }
        migrate_legacy_order_backups(&root, &ctx.profile_dir, &profile_name);
        settings.profile = profile_name.clone();
        let game_version = crate::game_version::detect_game_version(&ctx.game_dir);
        // 恢复上次运行保存的下载项 N 网来源（重启后仍可按 N 网 ID 识别重复安装、查看来源）。
        let persisted_download_sources = crate::download_sources::load(&root);

        let mut svc = Self {
            root: active_root,
            manager_root: root,
            settings_root,
            app_root,
            settings,
            caches,
            phase: Phase::Editing,
            profile_name,
            profile_dir: ctx.profile_dir,
            instance_ini: ctx.instance_ini,
            game_config_dir: ctx.game_config_dir,
            mods_dir: ctx.mods_dir,
            overwrite_dir: ctx.overwrite_dir,
            game_dir: ctx.game_dir,
            local_appdata_dir: ctx.local_appdata_dir,
            documents_dir: ctx.documents_dir,
            profiles: ctx.profiles,
            instance_file: ctx.instance_file,
            instance: ctx.instance,
            modlist,
            plugins_txt,
            loadorder,
            profile_file,
            profile_settings,
            ccc,
            collapsed,
            pending_launch: None,
            preparing_launch: None,
            last_launch_timing: None,
            last_launch_exit: None,
            vfs: VfsRuntime::new(),
            gui_session: false,
            mo2_compat: Mo2CompatShim::new(),
            monitor: None,
            running_pid: None,
            running_title: None,
            state: Arc::new(state),
            task_queue: TaskQueue::new(),
            load_warnings,
            background: Vec::new(),
            pending_install: None,
            mod_update_running: false,
            dirty_plugins,
            downloads: DownloadRuntime {
                sources: persisted_download_sources,
                ..DownloadRuntime::default()
            },
            scan: ScanRuntime {
                pending: deferred_scan,
                virtual_async: deferred_scan,
                ..ScanRuntime::default()
            },
            nexus_link_status: NexusLinkStatus::Unknown,
            safe: SafeModeRuntime::default(),
            plugin_pids: Vec::new(),
            agent: AgentRuntime {
                bridge: None,
                name: DEFAULT_AGENT_NAME.to_owned(),
                link_status: AgentLinkStatus::Disabled,
                clients: HashMap::new(),
                linked_agent: None,
                revision: 0,
                state_version: 0,
                snapshot_cache: None,
            },
            recent_messages: Vec::new(),
            game_version,
            history: history::OperationHistory::default(),
        };
        svc.refresh_full();
        if deferred_scan {
            svc.spawn_initial_scan();
        }
        Ok(svc)
    }

    /// 启动 N 网 API 连通性检测（后台线程执行，结果经轮询写入 `nexus_link_status`）。
    pub(super) fn start_nexus_link_check(&mut self) {
        let key = self.settings.nexus_api_key.trim().to_owned();
        if key.is_empty() {
            self.nexus_link_status = NexusLinkStatus::Unknown;
            self.state_mut().nexus_link_status = NexusLinkStatus::Unknown;
            return;
        }
        self.nexus_link_status = NexusLinkStatus::Checking;
        self.state_mut().nexus_link_status = NexusLinkStatus::Checking;
        let task = self.task_queue.enqueue(TaskKind::NexusCheck);
        let (tx, rx) = mpsc::channel::<BackgroundOutcome>();
        let spawned = std::thread::Builder::new()
            .name("mossc-nexus-check".into())
            .spawn(move || {
                let res = crate::download::check_nexus_api_connection(&key);
                let _ = tx.send(BackgroundOutcome::NexusChecked(res));
            })
            .is_ok();
        if spawned {
            self.background.push(BackgroundJob {
                kind: TaskKind::NexusCheck,
                task,
                rx,
            });
            self.state_mut().background_jobs = self.background.len();
        } else {
            self.task_queue.finish(&task);
            self.nexus_link_status = NexusLinkStatus::Failed("无法启动连接检测线程".into());
            self.state_mut().nexus_link_status = self.nexus_link_status.clone();
        }
    }

    pub(super) fn cmd_check_nexus_connection(&mut self) -> Result<Vec<AppEvent>, AppError> {
        self.start_nexus_link_check();
        Ok(vec![
            AppEvent::Status("正在检测 N 网链接…".into()),
            AppEvent::StateUpdated(self.state.clone()),
        ])
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// 共享状态快照（界面会话持有同一份 `Arc`，避免整份深拷贝）。
    pub fn state_arc(&self) -> Arc<AppState> {
        Arc::clone(&self.state)
    }

    /// 可写状态快照入口：引用计数为 1 时原地修改，否则按需复制（拷贝时不影响已发出的旧快照）。
    pub(super) fn state_mut(&mut self) -> &mut AppState {
        self.agent.state_version = self.agent.state_version.wrapping_add(1);
        self.agent.snapshot_cache = None;
        Arc::make_mut(&mut self.state)
    }

    /// 统一日志目录：管理器根目录（软件安装根）下的 `logs`。
    pub(super) fn logs_dir(&self) -> PathBuf {
        self.app_root.join("logs")
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn profile_name(&self) -> &str {
        &self.profile_name
    }

    pub fn settings(&self) -> &LauncherSettings {
        &self.settings
    }

    pub fn is_running(&self) -> bool {
        self.phase.is_running()
    }

    pub fn task_queue_stats(&self) -> crate::tasks::TaskQueueStats {
        self.task_queue.stats()
    }

    /// 关闭：以非阻塞方式停止本地 Agent 通道、下载任务、VFS 工作线程与暂存清理。
    /// 关闭窗口时调用，必须尽快返回，避免界面线程等待后台线程。
    pub fn shutdown(&mut self) {
        // 停止本地 Agent 通道并移除端点文件（不等待 accept 线程 join）。
        if let Some(mut bridge) = self.agent.bridge.take() {
            bridge.stop();
        }
        self.agent.link_status = AgentLinkStatus::Disabled;
        self.agent.clients.clear();
        // 监视线程可能仍在等待真实进程退出；此处只放弃句柄（线程分离），不阻塞界面退出。
        self.monitor = None;
        self.preparing_launch = None;
        self.state_mut().launch_preparing = false;
        // 通知下载线程停止，不等待网络分片线程收尾（它们会随进程退出结束）。
        for job in &self.downloads.jobs {
            job.request_cancel();
        }
        self.downloads.jobs.clear();
        self.background.clear();
        self.vfs.shutdown();
        self.mo2_compat.stop();
        if let Some(p) = self.pending_install.take() {
            if let Some(staging) = p.source.staging_dir() {
                // 暂存目录可能包含大量解压文件，删除放到后台线程，避免关闭窗口时卡顿。
                cleanup_staging_async(staging.to_path_buf());
            }
        }
    }

    // ───────────────────────── 命令分发 ─────────────────────────
    /// 被 Agent 命令调用时的安全模式/运行态限制已由 handle_command 处理。
    pub(super) fn ok_state(&self, msg: impl Into<String>) -> Vec<AppEvent> {
        vec![
            AppEvent::Status(msg.into()),
            AppEvent::StateUpdated(self.state.clone()),
        ]
    }

    // ───────────────────────── 基础命令 ─────────────────────────

    pub(super) fn cmd_refresh(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let settings = LauncherSettings::load(&self.settings_root)?;
        self.reload_from_disk(settings)?;
        // 刷新必须重新完成全量文件扫描，写入新的扫描耗时并重建冲突目录/虚拟 Data 缓存。
        let started = Instant::now();
        let layers = self.conflict_layers();
        let enabled = self.modlist.enabled_mods_low_to_high();
        let game_data_dir = self.game_dir.join("Data");
        let mods_dir = self.mods_dir.clone();
        let overwrite_dir = self.overwrite_dir.clone();
        let scanned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            build_prepared_scan(layers, enabled, game_data_dir, mods_dir, overwrite_dir)
        }))
        .unwrap_or_else(|_| Err("刷新索引线程异常终止".to_owned()));
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.;
        match scanned {
            Ok(mut scan) => {
                scan.elapsed_ms = elapsed_ms;
                self.apply_prepared_scan(scan);
            }
            Err(msg) => {
                self.scan.elapsed_ms = Some(elapsed_ms);
                self.scan.pending = false;
                self.refresh_full();
                self.load_warnings
                    .push(format!("刷新文件扫描失败：{msg}"));
            }
        }
        self.task_queue.begin_epoch();
        Ok(self.ok_state("已刷新（清空会话缓存并重新读盘）"))
    }

    pub(super) fn reload_from_disk(&mut self, settings: LauncherSettings) -> Result<(), AppError> {
        let vfs = std::mem::replace(&mut self.vfs, VfsRuntime::new());
        let collapsed = self.collapsed.clone();
        // 刷新重载会重建整个 AppService；Agent 通道及其连接状态必须保留，否则外部 Agent 会被断开。
        let agent_bridge = self.agent.bridge.take();
        let agent_name = self.agent.name.clone();
        let agent_link_status = self.agent.link_status.clone();
        let agent_clients = self.agent.clients.clone();
        let agent_linked = self.agent.linked_agent.clone();
        let agent_revision = self.agent.revision;
        let agent_state_version = self.agent.state_version;
        let recent_messages = self.recent_messages.clone();
        let download_sources = std::mem::take(&mut self.downloads.sources);
        let manager_root = self.manager_root.clone();
        let settings_root = self.settings_root.clone();
        match Self::load_with_deferred_roots(
            manager_root,
            settings_root,
            settings,
            collapsed,
            false,
        ) {
            Ok(mut new) => {
                new.vfs = vfs;
                new.task_queue = std::mem::take(&mut self.task_queue);
                new.task_queue.begin_epoch();
                new.agent.bridge = agent_bridge;
                new.agent.name = agent_name;
                new.agent.link_status = agent_link_status;
                new.agent.clients = agent_clients;
                new.agent.linked_agent = agent_linked;
                new.agent.revision = agent_revision;
                new.agent.state_version = agent_state_version;
                new.recent_messages = recent_messages;
                new.downloads.sources = download_sources;
                new.state_mut().download_meta = new.downloads.sources.clone();
                new.state_mut().agent_name = new.agent.name.clone();
                new.state_mut().agent_link_status = new.agent.link_status.clone();
                new.state_mut().agent_port = new.agent.bridge.as_ref().map(|b| b.port());
                new.state_mut().scan_elapsed_ms = new.scan.elapsed_ms;
                *self = new;
                Ok(())
            }
            Err(e) => {
                self.vfs = vfs;
                self.agent.bridge = agent_bridge;
                self.downloads.sources = download_sources;
                Err(e)
            }
        }
    }
}

impl Drop for AppService {
    fn drop(&mut self) {
        self.vfs.shutdown();
        self.mo2_compat.stop();
        self.history.clear();
    }
}

// ───────────────────────── 辅助模块 ─────────────────────────

// 生命周期、状态、索引与通用辅助见上方 `mod`/`impl`；各领域命令位于同名子模块。