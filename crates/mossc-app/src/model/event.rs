//! 应用事件定义。

use std::sync::Arc;

use super::data::*;
use crate::launch::LaunchPreview;

/// 应用事件（由命令处理返回，或由后台线程/队列产生）。
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// 完整状态快照；服务层与界面共享同一份不可变快照，常规命令与轮询不再深拷贝整个 `AppState`。
    StateUpdated(Arc<AppState>),
    Status(String),
    Error(String),
    MetaEditor {
        id: i64,
        name: String,
        version: String,
        notes: String,
    },
    /// 批量元数据编辑弹窗数据（ids 为所选模组行 id）。
    BatchMetaEditor {
        ids: Vec<i64>,
        version: String,
        notes: String,
    },
    ExecutableEditor(ExecutableEditorData),
    /// 模组只读信息面板数据。
    ModInfo(ModInfoData),
    /// 配置档案管理器快照。
    ProfileManager(ProfileManagerData),
    /// 档案 INI 编辑器数据（Skyrim.ini / SkyrimPrefs.ini）。
    GameIniEditor(GameIniEditorData),
    /// 实例管理器快照。
    InstanceManager(InstanceManagerData),
    /// 存档详情面板数据。
    SaveInfo(SaveInfoData),
    /// 软件设置只读快照。
    Settings(SettingsData),
    /// 数据页文件实时预览快照。
    DataPreview(DataPreviewData),
    /// 排序备份列表数据。
    OrderBackupList(OrderBackupListData),
    /// 安装预览已就绪。
    InstallPreview(InstallPreviewData),
    /// 命名弹窗提交的名称与已有模组同名：界面应切换到 替换 / 覆盖 / 新增 选择弹窗。
    InstallNameConflict { existing: String },
    /// 内置资源管理器视角选择弹窗数据（主题化弹窗，可浏览桌面/磁盘/文件）。
    ExplorerPicker(ExplorerPickerData),
    /// 后台安装进度更新（用于进度条弹窗）。
    InstallProgress(InstallProgressData),
    /// 通用长任务进度更新（删除模组/启动程序等进度条弹窗）。
    TaskProgress(TaskProgressData),
    /// 通用长任务完成，关闭进度条弹窗。
    TaskProgressDone,
    /// 外部主题 / 语言 / 插件安装成功（界面据此刷新设置下拉与插件按钮）。
    ExtensionInstalled {
        kind: ExtensionKind,
        id: String,
        name: String,
    },
    /// 下载项只读信息面板数据。
    DownloadInfo(DownloadInfoData),
    /// 仅下载任务列表/进度变化（不携带整份 AppState，避免高频轮询克隆全部模组与插件）。
    DownloadTasksUpdated {
        tasks: Vec<DownloadTaskData>,
        active: usize,
    },
    /// 手动更新检查任务开始/结束（轻量运行状态，不触发整份状态刷新）。
    ModUpdateRunning(bool),
    /// 单个模组查询到最新 N 网版本（轻量更新对应模组版本状态）。
    ModVersionUpdated { name: String, newest_version: String },
    /// N 网 nxm 链接已受理，下载任务开始（界面切换到下载页）。
    DownloadTaskStarted { id: u64 },
    /// 未配置 N 网 API Key，需打开设置 → Nexus Mods 页面填写。
    OpenNexusSettings,
    /// 本机 Agent 扫描结果。
    AgentChoices(Vec<AgentChoice>),
    /// Overwrite 输出层顶层条目（已排序、过滤符号链接），界面据此打开“移动数据…”对话框。
    OverwriteEntries { entries: Vec<String> },
    /// 封装包安装完成（状态已刷新）。
    InstallFinished { name: String, file_count: usize, is_fomod: bool, mode: InstallMode },
    LaunchConfirm(LaunchPreview),
    /// 点击运行后立即返回：正在非阻塞准备启动（界面显示阶段提示并短周期轮询）。
    LaunchPreparing(String),
    /// 已进入安全模式：界面应关闭弹窗/浮层、返回主界面并弹出警告提示。
    SafeMode { reason: String },
    LaunchStarted {
        pid: u32,
        title: String,
        compat: String,
    },
    LaunchFinished {
        code: u32,
        message: String,
    },
    /// 启动监视线程未能返回真实退出码（等待/读取失败或线程异常断开）。
    LaunchMonitorFailed {
        message: String,
    },
    LaunchDiagnostics(String),
    /// 诊断包已导出（设置 → 诊断页展示最近一次导出位置）。
    DiagnosticsExported {
        path: String,
        entries: usize,
        bytes: u64,
    },
    /// 可分享模组清单已导出（设置 → 诊断页展示最近一次导出位置）。
    ModListExported {
        path: String,
        mods: usize,
        plugins: usize,
        bytes: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_default_is_editing() {
        assert_eq!(Phase::default(), Phase::Editing);
        assert!(!Phase::default().is_running());
        assert!(Phase::Running.is_running());
    }

    #[test]
    fn relations_map_is_bidirectional() {
        use mossc_core::conflict::{ConflictFile, ConflictReport};
        let report = ConflictReport {
            unique_files: 0,
            conflicting_files: 1,
            mods: Vec::new(),
            conflicts: vec![ConflictFile {
                path: "a.dds".into(),
                winner: "High".into(),
                losers: vec!["Low".into()],
            }],
            warnings: Vec::new(),
        };
        let map = AppState::relations_from_report(&report);
        assert_eq!(map["High"]["Low"], 1);
        assert_eq!(map["Low"]["High"], 2);
    }
}
