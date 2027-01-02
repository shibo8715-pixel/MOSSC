//! 命令元数据：集中声明命令是否进入操作历史、历史标签与需要捕获的模组范围。
//!
//! 新增命令时只在 [`history_command`] 中登记一次，历史模块、界面与测试无需再维护
//! 第二份命令名/标签映射。

use super::AppCommand;

/// 命令对应的操作历史元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryCommandMeta {
    /// 展示在操作历史列表与状态栏中的中文操作名称。
    pub label: &'static str,
    /// 需要随命令一起捕获前后内容的模组 `meta.ini` 所属行 id。
    pub meta_mod_ids: Vec<i64>,
    /// 是否跟踪 `mods/` 顶层目录变化以生成新建/改名目录操作。
    pub track_dirs: bool,
}

/// 返回命令对应的操作历史元数据；不需要记录历史的命令返回 `None`。
pub fn history_command(cmd: &AppCommand) -> Option<HistoryCommandMeta> {
    let (label, meta_mod_ids, track_dirs) = match cmd {
        AppCommand::ToggleMod(id) => ("启用/停用模组", vec![*id], false),
        AppCommand::MoveMod { from, .. } => ("调整模组顺序", vec![*from], false),
        AppCommand::MoveMods { .. } => ("批量调整模组顺序", Vec::new(), false),
        AppCommand::CreateMod { .. } => ("新建模组", Vec::new(), true),
        AppCommand::CreateSeparator { .. } => ("新建分隔符", Vec::new(), true),
        AppCommand::RenameSeparator { .. } => ("重命名分隔符", Vec::new(), true),
        AppCommand::RemoveSeparator { .. } => ("移除分隔符", Vec::new(), true),
        AppCommand::SetAllModsEnabled { .. } => ("全部启用/停用模组", Vec::new(), false),
        AppCommand::SetModsEnabled { .. } => ("批量启用/停用模组", Vec::new(), false),
        AppCommand::MoveModsToGroup { .. } => ("批量移入分组", Vec::new(), false),
        AppCommand::SetSeparatorModsEnabled { .. } => ("批量启用/停用分组模组", Vec::new(), false),
        AppCommand::RenameMod { id, .. } => ("重命名模组", vec![*id], true),
        AppCommand::SaveMeta { id, .. } => ("保存模组信息", vec![*id], false),
        AppCommand::SaveMetaBatch { ids, .. } => ("批量编辑模组信息", ids.clone(), false),
        AppCommand::TogglePlugin { .. } => ("启用/停用插件", Vec::new(), false),
        AppCommand::SetPluginsEnabled { .. } => ("批量启用/停用插件", Vec::new(), false),
        AppCommand::MovePlugin { .. } => ("调整插件顺序", Vec::new(), false),
        AppCommand::MovePlugins { .. } => ("批量调整插件顺序", Vec::new(), false),
        AppCommand::SetPluginOptional { .. } => ("设置插件可选状态", Vec::new(), false),
        AppCommand::RestoreModOrder => ("恢复模组顺序", Vec::new(), false),
        AppCommand::RestorePluginOrder => ("恢复插件顺序", Vec::new(), false),
        AppCommand::RestoreModOrderBackup(_) => ("恢复模组排序备份", Vec::new(), false),
        AppCommand::RestorePluginOrderBackup(_) => ("恢复插件排序备份", Vec::new(), false),
        AppCommand::SaveGameIni { .. } => ("编辑实例游戏配置", Vec::new(), false),
        _ => return None,
    };
    Some(HistoryCommandMeta {
        label,
        meta_mod_ids,
        track_dirs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_meta_is_centralized_for_key_commands() {
        let meta = history_command(&AppCommand::SaveMeta {
            id: 7,
            version: "1".into(),
            notes: String::new(),
        })
        .unwrap();
        assert_eq!(meta.label, "保存模组信息");
        assert_eq!(meta.meta_mod_ids, vec![7]);
        assert!(!meta.track_dirs);

        let batch = history_command(&AppCommand::SaveMetaBatch {
            ids: vec![1, 2],
            version: String::new(),
            notes: String::new(),
        })
        .unwrap();
        assert_eq!(batch.label, "批量编辑模组信息");
        assert_eq!(batch.meta_mod_ids, vec![1, 2]);

        assert!(history_command(&AppCommand::Refresh).is_none());
    }
}
