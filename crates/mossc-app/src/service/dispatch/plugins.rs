//! plugins 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::SetPluginsEnabled { names, enabled } => {
                self.cmd_set_plugins_enabled(&names, enabled)
            }
            AppCommand::MovePlugins { names, to } => self.cmd_move_plugins(&names, to),
            AppCommand::TogglePlugin(name) => self.cmd_toggle_plugin(name),
            AppCommand::MovePlugin { from, to } => self.cmd_move_plugin(from, to),
            AppCommand::SetPluginOptional { mod_id, plugin, optional } => {
                self.cmd_set_plugin_optional(mod_id, plugin, optional)
            }
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}