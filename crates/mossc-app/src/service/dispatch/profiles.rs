//! profiles 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::SwitchProfile(name) => self.cmd_switch_profile(name),
            AppCommand::Refresh => self.cmd_refresh(),
            AppCommand::LoadProfileManager => Ok(vec![AppEvent::ProfileManager(self.profile_manager_snapshot())]),
            AppCommand::CreateProfile { name } => self.cmd_create_profile(name),
            AppCommand::CopyProfile { source, name } => self.cmd_copy_profile(source, name),
            AppCommand::RenameProfile { old, new } => self.cmd_rename_profile(old, new),
            AppCommand::RemoveProfile(name) => self.cmd_remove_profile(name),
            AppCommand::UpdateProfileSettings {
                profile,
                local_saves,
                local_settings,
                automatic_archive_invalidation,
            } => self.cmd_update_profile_settings(
                profile,
                local_saves,
                local_settings,
                automatic_archive_invalidation,
            ),
            AppCommand::LoadGameIni { file } => self.cmd_load_game_ini(file),
            AppCommand::SaveGameIni { file, content } => self.cmd_save_game_ini(file, content),
            AppCommand::LoadInstanceManager => Ok(vec![AppEvent::InstanceManager(self.instance_manager_snapshot())]),
            AppCommand::CreateInstance { name, data_dir, game_path } => {
                self.cmd_create_instance(name, data_dir, game_path)
            }
            AppCommand::BrowseInstanceFolder { kind, path } => self.cmd_browse_instance_folder(kind, path),
            AppCommand::RenameInstance { ini_path, new_name } => self.cmd_rename_instance(ini_path, new_name),
            AppCommand::DeleteInstance(ini_path) => self.cmd_delete_instance(ini_path),
            AppCommand::SwitchInstance(ini_path) => self.cmd_switch_instance(ini_path),
            AppCommand::UpdateInstanceGamePath { ini_path, game_path } => {
                self.cmd_update_instance_game_path(ini_path, game_path)
            }
            AppCommand::OpenInstanceIni(ini_path) => self.cmd_open_instance_ini(ini_path),
            AppCommand::ExportDiagnostics => self.cmd_export_diagnostics(),
            AppCommand::ExportModList => self.cmd_export_modlist(),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}