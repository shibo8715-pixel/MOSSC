//! mods 领域命令路由。

use super::*;

pub(super) trait Handler {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch;
}

impl Handler for AppService {
    fn route(&mut self, cmd: AppCommand) -> DomainDispatch {
        let result = match cmd {
            AppCommand::RenameMod { id, name } => self.cmd_rename_mod(id, name),
            AppCommand::OpenExplorer(target) => self.cmd_open_explorer(target),
            AppCommand::LoadDataPreview { path, source } => self.cmd_load_data_preview(path, source),
            AppCommand::MoveOverwriteData { entries, target_mod } => {
                self.cmd_move_overwrite_data(entries, target_mod)
            }
            AppCommand::SetSeparatorModsEnabled { id, enabled } => {
                self.cmd_set_separator_mods_enabled(id, enabled)
            }
            AppCommand::ToggleMod(id) => self.cmd_toggle_mod(id),
            AppCommand::MoveMod { from, to } => self.cmd_move_mod(from, to),
            AppCommand::MoveMods { ids, to } => self.cmd_move_mods(&ids, to),
            AppCommand::SetWarningIgnored { key, ignored } => {
                self.cmd_set_warning_ignored(key, ignored)
            }
            AppCommand::ToggleSeparator(id) => self.cmd_toggle_separator(id),
            AppCommand::CreateMod { name } => self.cmd_create_mod(name),
            AppCommand::CreateSeparator(name) => self.cmd_create_separator(name),
            AppCommand::RenameSeparator { id, name } => self.cmd_rename_separator(id, name),
            AppCommand::RemoveSeparator(id) => self.cmd_remove_separator(id),
            AppCommand::SetAllModsEnabled(enabled) => self.cmd_set_all_mods_enabled(enabled),
            AppCommand::SetModsEnabled { ids, enabled } => self.cmd_set_mods_enabled(&ids, enabled),
            AppCommand::MoveModsToGroup { ids, separator_id } => {
                self.cmd_move_mods_to_group(&ids, separator_id)
            }
            AppCommand::UninstallMods(ids) => self.cmd_uninstall_mods(&ids),
            AppCommand::BackupModOrder => self.cmd_backup_mod_order(),
            AppCommand::RestoreModOrder => self.cmd_restore_mod_order(),
            AppCommand::BackupPluginOrder => self.cmd_backup_plugin_order(),
            AppCommand::RestorePluginOrder => self.cmd_restore_plugin_order(),
            AppCommand::LoadOrderBackups(kind) => self.cmd_load_order_backups(kind),
            AppCommand::RestoreModOrderBackup(name) => self.cmd_restore_mod_order_backup(name),
            AppCommand::RestorePluginOrderBackup(name) => {
                self.cmd_restore_plugin_order_backup(name)
            }
                        AppCommand::CleanOverwrite => self.cmd_clean_overwrite(),
            AppCommand::LoadOverwriteEntries => self.cmd_load_overwrite_entries(),
            AppCommand::LoadMeta(id) => self.cmd_load_meta(id),
            AppCommand::SaveMeta { id, version, notes } => self.cmd_save_meta(id, version, notes),
            AppCommand::LoadBatchMeta { ids } => self.cmd_load_batch_meta(ids),
            AppCommand::SaveMetaBatch { ids, version, notes } => {
                self.cmd_save_meta_batch(ids, version, notes)
            }
            AppCommand::LoadModInfo(id) => self.cmd_load_mod_info(id),
            AppCommand::ExtractBsa(path) => self.cmd_extract_bsa(path),
            AppCommand::BrowseBsaPackFolder(path) => self.cmd_browse_bsa_pack_folder(path),
            AppCommand::PackBsa(source) => self.cmd_pack_bsa(source),
                        AppCommand::UninstallMod(id) => self.cmd_uninstall_mod(id),
            other => return DomainDispatch::Pass(other),
        };
        DomainDispatch::Handled(result)
    }
}