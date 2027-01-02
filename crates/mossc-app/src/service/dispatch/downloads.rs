//! downloads 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::OpenModNexusPage(id) => self.cmd_open_mod_nexus_page(id),
            AppCommand::OpenDownloadSource(name) => self.cmd_open_download_source(name),
            AppCommand::LoadDownloadInfo(name) => self.cmd_load_download_info(name),
            AppCommand::CancelDownload(id) => self.cmd_cancel_download(id),
            AppCommand::RetryDownload(id) => self.cmd_retry_download(id),
            AppCommand::SetDownloadOptions {
                speed_limit_kbps,
                retry_count,
                max_concurrent,
            } => self.cmd_set_download_options(speed_limit_kbps, retry_count, max_concurrent),
            AppCommand::DismissDownloadTask(id) => self.cmd_dismiss_download_task(id),
            AppCommand::RegisterNxmProtocol => self.cmd_register_nxm_protocol(),
            AppCommand::CheckModsUpdates(ids) => self.cmd_check_mods_updates(&ids),
            AppCommand::CheckModUpdates(id) => self.cmd_check_mod_updates(id),
            AppCommand::CheckAllModUpdates => self.cmd_check_all_mod_updates(),
            AppCommand::CheckNexusConnection => self.cmd_check_nexus_connection(),
            AppCommand::OpenNexusPage => self.cmd_open_nexus_page(),
            AppCommand::OpenNexusAccountPage => self.cmd_open_nexus_account_page(),
            AppCommand::DeleteDownload(name) => self.cmd_delete_download(name),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}