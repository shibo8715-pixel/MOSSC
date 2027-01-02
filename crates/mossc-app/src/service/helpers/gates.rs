//! 运行中/准备启动阶段的命令门闸提示。

use super::super::*;

pub fn running_block_message(cmd: &AppCommand) -> Option<String> {
    match cmd {
        AppCommand::RequestLaunchDiagnostics
        | AppCommand::LaunchFinished(_)
        | AppCommand::LoadMeta(_)
        | AppCommand::LoadExecutableEditor(_)
        | AppCommand::BrowseExecutableBinary(_)
        | AppCommand::NewExecutable { .. }
        | AppCommand::NewExecutableFromData { .. }
        | AppCommand::LoadDataPreview { .. }
        | AppCommand::LoadModInfo(_)
        | AppCommand::LoadSaveInfo(_)
        | AppCommand::LoadSettings
        | AppCommand::LoadProfileManager
        | AppCommand::LoadGameIni { .. }
        | AppCommand::LoadInstanceManager
        | AppCommand::OpenNexusPage
        | AppCommand::OpenNexusAccountPage
        | AppCommand::BrowseInstallFolder(_)
        | AppCommand::BrowseExtension { .. }
        | AppCommand::BrowseBsaPackFolder(_)
        | AppCommand::LoadDownloadInfo(_)
        | AppCommand::OpenDownloadSource(_)
        | AppCommand::OpenModNexusPage(_)
        | AppCommand::OpenExplorer(_)
        | AppCommand::OpenInstanceIni(_)
        | AppCommand::DismissDownloadTask(_)
        | AppCommand::RetryDownload(_)
        | AppCommand::SetDownloadOptions { .. }
        | AppCommand::SetWarningIgnored { .. }
        | AppCommand::CheckNexusConnection
        | AppCommand::ExportDiagnostics
        | AppCommand::ExportModList
        | AppCommand::BrowseMo2ImportDirectory(_) => None,
        AppCommand::Run | AppCommand::LaunchConfirmed | AppCommand::RunToolPlugin(_) => Some(
            "已有程序正在运行，同一时间只允许一个进程；请等待它退出后再启动".into(),
        ),
        _ => Some(
            "当前有程序正在运行，编辑、写盘、切换 profile 与刷新均已锁定；请等待程序退出后再操作"
                .into(),
        ),
    }
}

pub fn preparing_block_message(cmd: &AppCommand) -> Option<String> {
    match cmd {
        AppCommand::RequestLaunchDiagnostics
        | AppCommand::LoadMeta(_)
        | AppCommand::LoadExecutableEditor(_)
        | AppCommand::BrowseExecutableBinary(_)
        | AppCommand::NewExecutable { .. }
        | AppCommand::NewExecutableFromData { .. }
        | AppCommand::LoadDataPreview { .. }
        | AppCommand::LoadModInfo(_)
        | AppCommand::LoadSaveInfo(_)
        | AppCommand::LoadSettings
        | AppCommand::LoadProfileManager
        | AppCommand::LoadGameIni { .. }
        | AppCommand::LoadInstanceManager
        | AppCommand::OpenNexusPage
        | AppCommand::OpenNexusAccountPage
        | AppCommand::BrowseInstallFolder(_)
        | AppCommand::BrowseExtension { .. }
        | AppCommand::BrowseBsaPackFolder(_)
        | AppCommand::LoadDownloadInfo(_)
        | AppCommand::OpenDownloadSource(_)
        | AppCommand::OpenModNexusPage(_)
        | AppCommand::OpenExplorer(_)
        | AppCommand::OpenInstanceIni(_)
        | AppCommand::DismissDownloadTask(_)
        | AppCommand::RetryDownload(_)
        | AppCommand::SetDownloadOptions { .. }
        | AppCommand::SetWarningIgnored { .. }
        | AppCommand::CheckNexusConnection
        | AppCommand::ExportDiagnostics
        | AppCommand::ExportModList
        | AppCommand::BrowseMo2ImportDirectory(_) => None,
        AppCommand::Run | AppCommand::LaunchConfirmed | AppCommand::RunToolPlugin(_) => Some(
            "正在准备启动，请稍候；同一时间只允许启动一个程序".into(),
        ),
        _ => Some(
            "正在准备启动，编辑、写盘、切换 profile 与刷新暂时锁定；请稍候".into(),
        ),
    }
}