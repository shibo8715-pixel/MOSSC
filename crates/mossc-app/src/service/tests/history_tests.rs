//! 操作历史与批量元数据编辑相关服务层测试。

use crate::model::HistoryEntryState;
use super::*;

fn undo_labels(svc: &AppService) -> Vec<String> {
    svc.state()
        .history_entries
        .iter()
        .filter(|e| !matches!(e.state, HistoryEntryState::Undone))
        .map(|e| e.label.clone())
        .collect()
}

fn redo_labels(svc: &AppService) -> Vec<String> {
    svc.state()
        .history_entries
        .iter()
        .filter(|e| matches!(e.state, HistoryEntryState::Undone))
        .map(|e| e.label.clone())
        .collect()
}

#[test]
fn operation_history_undo_redo_limit_and_new_action_clears_redo() {
    let f = Fixture::new();
    let mut svc = f.open();
    let modlist = f.uk().join("modlist.txt");
    let high = mod_id(svc.state(), "HighMod");

    // 停用 HighMod → 撤回 → 重做。
    let ev = svc.handle_command(AppCommand::ToggleMod(high));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&modlist).contains("-HighMod"));
    assert_eq!(undo_labels(&svc).len(), 1, "操作记录应记下一步");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&modlist).contains("+HighMod"), "撤回后应恢复启用");
    assert_eq!(redo_labels(&svc).len(), 1);
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&modlist).contains("-HighMod"), "重做后应再次停用");
    assert!(redo_labels(&svc).is_empty());

    // 连续 4 次新建模组：操作记录上限 20 步，此前 1 步启停一并保留。
    let mods_dir = f.root.join("Mod/mods");
    for name in ["Hist1", "Hist2", "Hist3", "Hist4"] {
        let ev = svc.handle_command(AppCommand::CreateMod { name: name.into() });
        assert!(error_text_opt(&ev).is_none(), "{ev:?}");
        assert!(mods_dir.join(name).is_dir(), "{name} 应创建");
    }
    assert_eq!(undo_labels(&svc).len(), 5);
    assert_eq!(undo_labels(&svc)[0], "启用/停用模组");
    assert_eq!(
        undo_labels(&svc)[1..],
        ["新建模组", "新建模组", "新建模组", "新建模组"]
    );

    // 撤回最近 3 步：Hist4 / Hist3 / Hist2 的文件夹应被移除（暂存到 cache/undo-hold），Hist1 仍保留。
    for _ in 0..3 {
        let ev = svc.handle_command(AppCommand::UndoHistory);
        assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    }
    assert!(mods_dir.join("Hist1").is_dir());
    assert!(!mods_dir.join("Hist2").exists());
    assert!(!mods_dir.join("Hist3").exists());
    assert!(!mods_dir.join("Hist4").exists());
    assert_eq!(undo_labels(&svc).len(), 2);
    assert!(f.root.join("cache/undo-hold").is_dir(), "撤回的新增模组应暂存以便重做");

    // 重做 3 步：Hist2 / Hist3 / Hist4 恢复。
    for _ in 0..3 {
        let ev = svc.handle_command(AppCommand::RedoHistory);
        assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    }
    assert!(mods_dir.join("Hist2").is_dir());
    assert!(mods_dir.join("Hist3").is_dir());
    assert!(mods_dir.join("Hist4").is_dir());
    assert!(redo_labels(&svc).is_empty());

    // 撤回一步后执行新操作：重做记录被清空，不能再重做旧操作。
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(redo_labels(&svc).len(), 1);
    let ev = svc.handle_command(AppCommand::CreateMod { name: "AfterUndo".into() });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(redo_labels(&svc).is_empty(), "新操作应清空重做记录");
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_some());
}

#[test]
fn operation_history_undo_uninstall_and_meta_edit() {
    let f = Fixture::new();
    let mut svc = f.open();
    let low = mod_id(svc.state(), "LowMod");

    // 卸载模组直接移入回收站，不进入可撤回历史；目录已删除且不创建 uninstalled。
    let ev = svc.handle_command(AppCommand::UninstallMod(low));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let ev = wait_background(&mut svc);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(!f.root.join("Mod/mods/LowMod").exists());
    assert!(!f.root.join("uninstalled").exists());
    assert_eq!(
        undo_labels(&svc),
        vec!["移除模组（已移入系统回收站）"],
        "卸载不进入可自动撤回步骤，但留下不可撤回阻塞记录"
    );
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(
        error_text_opt(&ev).unwrap_or_default().contains("无法"),
        "阻塞步骤不得被跳过或自动撤回：{ev:?}"
    );

    // 保存模组 meta.ini → 撤回应恢复原内容。
    let s = svc.state().clone();
    let high = mod_id(&s, "HighMod");
    let meta_path = f.root.join("Mod/mods/HighMod/meta.ini");
    let before = fs::read(&meta_path).unwrap_or_default();
    let ev = svc.handle_command(AppCommand::SaveMeta {
        id: high,
        version: "9.9.9".into(),
        notes: "history-test".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let changed = read_text(&meta_path);
    assert!(changed.contains("notes=history-test"), "{changed}");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let after = fs::read(&meta_path).unwrap_or_default();
    assert_eq!(after, before, "撤回后 meta.ini 应恢复原内容");
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&meta_path).contains("notes=history-test"));
}

#[test]
fn operation_history_undo_mod_reorder_reuses_in_memory_state() {
    let f = Fixture::new();
    let mut svc = f.open();
    let low = mod_id(svc.state(), "LowMod");
    let high = mod_id(svc.state(), "HighMod");
    let modlist_path = f.uk().join("modlist.txt");
    let before = read_text(&modlist_path);
    // 放置一个仅在当前会话缓存中存在的哨兵；若撤销触发整库重载它会被清掉。
    svc.caches.game_data_files = Some(std::sync::Arc::new(vec!["__sentinel__.esp".into()]));
    let ev = svc.handle_command(AppCommand::MoveMod { from: low, to: high });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_ne!(read_text(&modlist_path), before, "移动排序应改写 modlist");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(read_text(&modlist_path), before, "撤回应恢复原排序");
    assert!(
        svc.caches
            .game_data_files
            .as_ref()
            .is_some_and(|v| v.iter().any(|p| p == "__sentinel__.esp")),
        "仅排序/档案文本变化应就地更新状态，不整库重载"
    );
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_ne!(read_text(&modlist_path), before, "重做应再次应用排序");
}

#[test]
fn operation_history_covers_batch_mod_operations_and_keeps_three_steps() {
    let f = Fixture::new();
    let mut svc = f.open();
    let modlist = f.uk().join("modlist.txt");
    let plugins = f.uk().join("plugins.txt");
    let low = mod_id(svc.state(), "LowMod");
    let high = mod_id(svc.state(), "HighMod");
    let extra = mod_id(svc.state(), "ExtraMod");

    // 1) 批量停用/启用：一次批量操作只占 1 步，插件联动也一起撤回。
    let before_modlist = read_text(&modlist);
    let before_plugins = read_text(&plugins);
    let ev = svc.handle_command(AppCommand::SetModsEnabled {
        ids: vec![low, high],
        enabled: false,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&modlist).contains("-LowMod"));
    assert!(read_text(&modlist).contains("-HighMod"));
    assert!(!read_text(&plugins).contains("*HighMod.esp"));
    assert_eq!(undo_labels(&svc).len(), 1);
    assert_eq!(undo_labels(&svc)[0], "批量启用/停用模组");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(read_text(&modlist), before_modlist, "批量停用撤回应恢复 modlist");
    assert_eq!(read_text(&plugins), before_plugins, "批量停用撤回应恢复 plugins.txt");
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&modlist).contains("-LowMod"));
    assert!(read_text(&modlist).contains("-HighMod"));
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");

    // 2) 批量拖拽排序：一次移动多个模组，撤回恢复原顺序。
    let before_modlist = read_text(&modlist);
    let ev = svc.handle_command(AppCommand::MoveMods {
        ids: vec![low, extra],
        to: high,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_ne!(read_text(&modlist), before_modlist);
    assert_eq!(undo_labels(&svc).last().map(String::as_str), Some("批量调整模组顺序"));
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(read_text(&modlist), before_modlist, "批量拖拽撤回应恢复原顺序");
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");

    // 3) 批量移入分组：撤回恢复原位置。
    let sep = mod_id(svc.state(), "分组_separator");
    let before_modlist = read_text(&modlist);
    let ev = svc.handle_command(AppCommand::MoveModsToGroup {
        ids: vec![low, extra],
        separator_id: sep,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(undo_labels(&svc).last().map(String::as_str), Some("批量移入分组"));
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(read_text(&modlist), before_modlist, "批量移入分组撤回应恢复原位置");
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");

    // 4) 批量卸载：直接移入回收站并从 modlist 移除，不进入自动撤回历史。
    let mods = f.root.join("Mod/mods");
    let before_modlist = read_text(&modlist);
    let ev = svc.handle_command(AppCommand::UninstallMods(vec![low, extra]));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let ev = wait_background(&mut svc);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(!mods.join("LowMod").exists() && !mods.join("ExtraMod").exists());
    assert!(!f.root.join("uninstalled").exists());
    assert_eq!(
        undo_labels(&svc).last().map(String::as_str),
        Some("移除模组（已移入系统回收站）"),
        "卸载应留下不可撤回的阻塞步骤，阻止误撤更早操作"
    );
    assert_ne!(read_text(&modlist), before_modlist);
    assert!(undo_labels(&svc).iter().all(|l| l != "批量卸载模组"));
}

#[test]
fn history_can_undo_selected_independent_step_and_guards_path_conflicts() {
    let f = Fixture::new();
    let mut svc = f.open();
    let low = mod_id(svc.state(), "LowMod");
    let high = mod_id(svc.state(), "HighMod");
    let low_meta = f.root.join("Mod/mods/LowMod/meta.ini");
    let high_meta = f.root.join("Mod/mods/HighMod/meta.ini");
    let before_low = fs::read(&low_meta).unwrap_or_default();
    // 两次分别编辑不同模组的 meta.ini，互不冲突，可任选其中较早一步单独撤回。
    let ev = svc.handle_command(AppCommand::SaveMeta {
        id: low,
        version: "2.0".into(),
        notes: "low-bulk".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let ev = svc.handle_command(AppCommand::SaveMeta {
        id: high,
        version: "3.0".into(),
        notes: "high-bulk".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let entries = svc.state().history_entries.clone();
    assert_eq!(entries.len(), 2);
    let low_id = entries[0].id;
    let high_id = entries[1].id;
    let ev = svc.handle_command(AppCommand::UndoHistoryEntry(low_id));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(fs::read(&low_meta).unwrap_or_default(), before_low);
    assert!(read_text(&high_meta).contains("notes=high-bulk"), "较新的独立步骤应保持不变");
    assert_eq!(
        svc.state().history_entries[0].state,
        crate::model::HistoryEntryState::Undone,
        "较早步骤应标记为已撤回"
    );
    let ev = svc.handle_command(AppCommand::RedoHistoryEntry(low_id));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&low_meta).contains("notes=low-bulk"));
    assert!(read_text(&high_meta).contains("notes=high-bulk"));

    // 同一文件被较新步骤修改后，直接撤回较早步骤应被拒绝并提示先处理后续步骤。
    let ev = svc.handle_command(AppCommand::SaveMeta {
        id: high,
        version: "4.0".into(),
        notes: "high-later".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let ev = svc.handle_command(AppCommand::UndoHistoryEntry(high_id));
    assert!(
        error_text_opt(&ev)
            .unwrap_or_default()
            .contains("后续步骤"),
        "较早步骤与后续步骤冲突时应拒绝：{ev:?}"
    );
    assert!(read_text(&high_meta).contains("notes=high-later"));
}

#[test]
fn operation_history_caps_at_twenty_steps() {
    let f = Fixture::new();
    let mut svc = f.open();
    for i in 0..25 {
        let ev = svc.handle_command(AppCommand::CreateMod { name: format!("Cap{i}") });
        assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    }
    assert_eq!(undo_labels(&svc).len(), 20);
    assert_eq!(undo_labels(&svc).iter().filter(|l| *l == "新建模组").count(), 20);
}

#[test]
fn batch_meta_edit_updates_all_and_undoes_as_one_step() {
    let f = Fixture::new();
    let mut svc = f.open();
    let s = svc.state().clone();
    let low = mod_id(&s, "LowMod");
    let high = mod_id(&s, "HighMod");
    let low_meta = f.root.join("Mod/mods/LowMod/meta.ini");
    let high_meta = f.root.join("Mod/mods/HighMod/meta.ini");
    write_file(&low_meta, b"[General]\nnotes=old-low\nversion=1.0\n");
    write_file(&high_meta, b"[General]\nnotes=old-high\nversion=1.1\n");
    let ev = svc.handle_command(AppCommand::Refresh);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");

    let ev = svc.handle_command(AppCommand::LoadBatchMeta { ids: vec![low, high] });
    assert!(
        ev.iter().any(|e| matches!(e, AppEvent::BatchMetaEditor { ids, .. } if ids.len() == 2)),
        "{ev:?}"
    );
    let before_low = fs::read(&low_meta).unwrap();
    let before_high = fs::read(&high_meta).unwrap();
    svc.caches.game_data_files = Some(std::sync::Arc::new(vec!["__sentinel__.esp".into()]));
    let ev = svc.handle_command(AppCommand::SaveMetaBatch {
        ids: vec![low, high],
        version: "2.0".into(),
        notes: "bulk".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    for path in [&low_meta, &high_meta] {
        let text = read_text(path);
        assert!(text.contains("version=2.0"), "{text}");
        assert!(text.contains("notes=bulk"), "{text}");
    }
    assert!(
        svc.caches
            .game_data_files
            .as_ref()
            .is_some_and(|v| v.iter().any(|p| p == "__sentinel__.esp")),
        "仅编辑 meta.ini 应走增量状态刷新，不重建虚拟 Data/冲突缓存"
    );
    for name in ["LowMod", "HighMod"] {
        let row = svc.state().mods.iter().find(|m| m.name == name).unwrap();
        assert!(row.detail.contains("版本 2.0"), "{row:?}");
        assert!(row.detail.contains("备注：bulk"), "{row:?}");
    }
    assert_eq!(
        undo_labels(&svc).last().map(String::as_str),
        Some("批量编辑模组信息")
    );
    // 一次撤回恢复两个模组的原内容，重做再次写入。
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(fs::read(&low_meta).unwrap(), before_low);
    assert_eq!(fs::read(&high_meta).unwrap(), before_high);
    assert!(
        svc.caches
            .game_data_files
            .as_ref()
            .is_some_and(|v| v.iter().any(|p| p == "__sentinel__.esp")),
        "撤回/重做 meta.ini 也应走增量刷新并保留无关缓存"
    );
    let ev = svc.handle_command(AppCommand::RedoHistory);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(read_text(&low_meta).contains("notes=bulk"));
    assert!(read_text(&high_meta).contains("notes=bulk"));
}

#[test]
fn history_refuses_to_undo_added_dir_modified_afterwards() {
    let f = Fixture::new();
    let mut svc = f.open();
    let ev = svc.handle_command(AppCommand::CreateMod { name: "EditedAfter".into() });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let dir = f.root.join("Mod/mods/EditedAfter");
    assert!(dir.is_dir());
    write_file(&dir.join("new_file.txt"), b"user content");
    let ev = svc.handle_command(AppCommand::UndoHistory);
    assert!(
        error_text_opt(&ev).unwrap_or_default().contains("已被修改"),
        "操作后被外部修改的目录不得自动撤回：{ev:?}"
    );
    assert!(dir.join("new_file.txt").is_file());
}

