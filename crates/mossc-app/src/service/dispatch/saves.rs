//! saves 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::LoadSaveInfo(name) => self.cmd_load_save_info(name),
            AppCommand::BackupSaves => self.cmd_backup_saves(),
            AppCommand::RestoreSaveBackup(name) => self.cmd_restore_save_backup(name),
            AppCommand::DeleteSave(name) => self.cmd_delete_save(name),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}