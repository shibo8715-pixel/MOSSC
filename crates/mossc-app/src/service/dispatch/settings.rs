//! settings 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::LoadSettings => self.cmd_load_settings(),
            AppCommand::SaveSettings {
                mods_dir,
                overwrite_dir,
                instance_ini,
                theme,
                language,
                nexus_username,
                nexus_api_key,
                show_download_details,
                compact_download_list,
                collapse_separators_on_start,
                show_unmanaged_mods,
                show_dirty_plugin_flags,
            } => self.cmd_save_settings(
                mods_dir,
                overwrite_dir,
                instance_ini,
                theme,
                language,
                nexus_username,
                nexus_api_key,
                show_download_details,
                compact_download_list,
                collapse_separators_on_start,
                show_unmanaged_mods,
                show_dirty_plugin_flags,
            ),
            AppCommand::SetTheme(theme) => self.cmd_set_theme(theme),
            AppCommand::SetLanguage(lang) => self.cmd_set_language(lang),
            AppCommand::RunToolPlugin(id) => self.cmd_run_tool_plugin(id),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}