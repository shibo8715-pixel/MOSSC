//! 模组/插件排序备份与恢复。

use super::super::*;

impl AppService {
    pub(crate) fn cmd_backup_mod_order(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let dest = write_order_backup(
            &self.mod_order_backup_dir(),
            "modlist",
            &self.modlist.to_bytes(),
        )?;
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("modlist")
            .to_owned();
        // 备份只改变备份计数，不重扫磁盘状态。
        self.state_mut().mod_order_backup_count = order_backup_files(&self.mod_order_backup_dir(), "modlist").len();
        Ok(self.ok_state(format!(
            "已备份模组排序：{name}（保留最近 {ORDER_BACKUP_KEEP} 份）"
        )))
    }

    pub(crate) fn cmd_restore_mod_order(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let dir = self.mod_order_backup_dir();
        let files = order_backup_files(&dir, "modlist");
        let Some(latest) = files.last() else {
            return Err(AppError("尚未备份模组排序，无法还原".into()));
        };
        let name = latest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("modlist")
            .to_owned();
        self.restore_mod_order_from(&name)
    }

    pub(crate) fn cmd_load_order_backups(
        &mut self,
        kind: crate::model::OrderBackupKind,
    ) -> Result<Vec<AppEvent>, AppError> {
        let (dir, prefix) = match kind {
            crate::model::OrderBackupKind::Mods => (self.mod_order_backup_dir(), "modlist"),
            crate::model::OrderBackupKind::Plugins => {
                (self.plugin_order_backup_dir(), "loadorder")
            }
        };
        let backups = order_backup_items(&dir, prefix);
        if backups.is_empty() {
            return Err(AppError(match kind {
                crate::model::OrderBackupKind::Mods => {
                    "尚未备份模组排序，无法还原".into()
                }
                crate::model::OrderBackupKind::Plugins => {
                    "尚未备份插件排序，无法还原".into()
                }
            }));
        }
        Ok(vec![AppEvent::OrderBackupList(
            crate::model::OrderBackupListData {
                kind,
                profile: self.profile_name.clone(),
                backups,
            },
        )])
    }

    pub(crate) fn cmd_restore_mod_order_backup(
        &mut self,
        file_name: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&file_name)?;
        self.restore_mod_order_from(&file_name)
    }

    fn restore_mod_order_from(&mut self, file_name: &str) -> Result<Vec<AppEvent>, AppError> {
        let dir = self.mod_order_backup_dir();
        let latest = order_backup_by_name(&dir, "modlist", file_name)?;
        let bytes = fs::read(&latest)
            .map_err(|e| AppError(format!("读取模组排序备份失败：{e}")))?;
        let ml = ModList::parse(&bytes)
            .map_err(|e| AppError(format!("模组排序备份无法解析：{e}")))?;
        let name = latest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("modlist")
            .to_owned();
        self.save_modlist(ml, "还原模组排序备份")?;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!("已还原模组排序备份：{name}")))
    }

    pub(crate) fn cmd_backup_plugin_order(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let dest = write_order_backup(
            &self.plugin_order_backup_dir(),
            "loadorder",
            &self.loadorder.to_bytes(),
        )?;
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("loadorder")
            .to_owned();
        self.state_mut().plugin_order_backup_count =
            order_backup_files(&self.plugin_order_backup_dir(), "loadorder").len();
        Ok(self.ok_state(format!(
            "已备份插件排序：{name}（保留最近 {ORDER_BACKUP_KEEP} 份）"
        )))
    }

    pub(crate) fn cmd_restore_plugin_order(&mut self) -> Result<Vec<AppEvent>, AppError> {
        let dir = self.plugin_order_backup_dir();
        let files = order_backup_files(&dir, "loadorder");
        let Some(latest) = files.last() else {
            return Err(AppError("尚未备份插件排序，无法还原".into()));
        };
        let name = latest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("loadorder")
            .to_owned();
        self.restore_plugin_order_from(&name)
    }

    pub(crate) fn cmd_restore_plugin_order_backup(
        &mut self,
        file_name: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        validate_top_level_name(&file_name)?;
        self.restore_plugin_order_from(&file_name)
    }

    fn restore_plugin_order_from(&mut self, file_name: &str) -> Result<Vec<AppEvent>, AppError> {
        let dir = self.plugin_order_backup_dir();
        let latest = order_backup_by_name(&dir, "loadorder", file_name)?;
        let bytes = fs::read(&latest)
            .map_err(|e| AppError(format!("读取插件排序备份失败：{e}")))?;
        let lo = LoadOrder::parse(&bytes)
            .map_err(|e| AppError(format!("插件排序备份无法解析：{e}")))?;
        let name = latest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("loadorder")
            .to_owned();
        AtomicStore::save(&self.profile_dir.join("loadorder.txt"), &lo.to_bytes())
            .map_err(|e| AppError(format!("写入 loadorder.txt 失败（还原备份）：{e}")))?;
        self.loadorder = lo;
        self.caches.plugin_view = None;
        self.pending_launch = None;
        self.refresh_full();
        Ok(self.ok_state(format!("已还原插件排序备份：{name}")))
    }
}
