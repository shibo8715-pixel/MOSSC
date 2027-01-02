//! install 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::PreviewInstall(name) => self.cmd_preview_install(name),
            AppCommand::ConfirmInstall { mode, name } => self.cmd_confirm_install(mode, name),
            AppCommand::ToggleInstallOption { step, group, plugin } => {
                self.cmd_toggle_install_option(step, group, plugin)
            }
            AppCommand::CancelInstall => self.cmd_cancel_install(),
            AppCommand::BrowseInstallFolder(path) => self.cmd_browse_install_folder(path),
            AppCommand::BrowseExtension { kind, path } => self.cmd_browse_extension(kind, path),
            AppCommand::InstallPluginFolder(path) => self.cmd_install_plugin_folder(path),
            AppCommand::InstallExtensionFile { kind, path } => {
                self.cmd_install_extension_file(kind, path)
            }
            AppCommand::PreviewInstallFolder(path) => self.cmd_preview_install_folder(path),
            AppCommand::PreviewInstallArchive(path) => self.cmd_preview_install_archive(path),
            AppCommand::ReinstallMod(id) => self.cmd_reinstall_mod(id),
            AppCommand::BackupMod(id) => self.cmd_backup_mod(id),
            AppCommand::PreviewReinstall(name) => self.cmd_preview_reinstall(name),
            AppCommand::HandleNxmLink(raw) => self.cmd_handle_nxm_link(raw),
            AppCommand::BrowseMo2ImportDirectory(path) => self.cmd_browse_mo2_import_directory(path),
            AppCommand::ImportMo2Instance { source, thorough } => {
                self.cmd_import_mo2_instance(source, thorough)
            }
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}