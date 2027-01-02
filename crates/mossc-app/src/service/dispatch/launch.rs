//! launch 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::SelectExecutable(index) => self.cmd_select_executable(index),
            AppCommand::Run => self.cmd_run(),
            AppCommand::LaunchConfirmed => self.cmd_launch_confirmed(),
            AppCommand::LoadExecutableEditor(index) => self.cmd_load_executable_editor(index),
            AppCommand::BrowseExecutableBinary(path) => self.cmd_browse_executable_binary(path),
            AppCommand::NewExecutable { binary } => self.cmd_new_executable(binary),
            AppCommand::NewExecutableFromData { path, source } => {
                self.cmd_new_executable_from_data(path, source)
            }
            AppCommand::AddExecutable {
                title,
                binary,
                arguments,
                working_directory,
                output_mod,
            } => self.cmd_add_executable(
                title,
                binary,
                arguments,
                working_directory,
                output_mod,
            ),
            AppCommand::RemoveExecutable(index) => self.cmd_remove_executable(index),
            AppCommand::SaveExecutable {
                index,
                title,
                binary,
                arguments,
                working_directory,
                output_mod,
            } => self.cmd_save_executable(
                index,
                title,
                binary,
                arguments,
                working_directory,
                output_mod,
            ),
            AppCommand::RequestLaunchDiagnostics => self.cmd_request_launch_diagnostics(),
            AppCommand::LaunchFinished(code) => self.cmd_launch_finished(code),
            AppCommand::EnterSafeMode { reason } => self.cmd_enter_safe_mode(reason),
            AppCommand::ExitSafeMode => self.cmd_exit_safe_mode(),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}