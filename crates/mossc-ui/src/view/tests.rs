use crate::ui_model::{
    available_mod_separators, build_mod_view, build_mod_view_filtered, build_plugin_view,
    row_visual, separator_child_count, separator_visual, ModSeparatorGroup, PluginGroup,
    RowVisual,
};
use mossc_app::AppService;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn write(p: &Path, bytes: impl AsRef<[u8]>) {
    if let Some(d) = p.parent() {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(p, bytes.as_ref()).unwrap();
}

fn tes4(flags: u32) -> Vec<u8> {
    let mut v = vec![0u8; 24];
    v[0..4].copy_from_slice(b"TES4");
    v[4..8].copy_from_slice(&(0u32).to_le_bytes());
    v[8..12].copy_from_slice(&flags.to_le_bytes());
    v
}

fn fixture() -> PathBuf {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("mossc-ui-unit-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let game = root.join("game");
    let mods = root.join("Mod/mods");
    let tools = root.join("Tools");
    write(&tools.join("SKSE.exe"), b"fake");
    write(&tools.join("Pandora.exe"), b"fake");
    for m in ["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm"] {
        write(&game.join("Data").join(m), &tes4(1));
    }
    write(&game.join("Data/DataFile.txt"), b"data");
    write(&mods.join("LowMod/textures/a.dds"), b"low");
    write(&mods.join("HighMod/Textures/A.dds"), b"high");
    write(&mods.join("HighMod/HighMod.esp"), &tes4(0));
    write(&mods.join("HighMod/meta.ini"), b"[General]\nversion=1.0\nnotes=high\n");
    write(&mods.join("DisabledMod/Disabled.txt"), b"disabled");
    write(&mods.join("ExtraMod/Extra.txt"), b"extra");
    write(&root.join("overwrite/test.txt"), b"ow");
    write(&root.join("downloads/foo.zip"), b"zip");
    write(&root.join("downloads/bar/readme.txt"), b"r");
    write(&root.join("profiles/UK/modlist.txt"), "+HighMod\n+LowMod\n-DisabledMod\n-分组_separator\n-ExtraMod\n*DLC: Dawnguard.esm\n");
    write(&root.join("profiles/UK/plugins.txt"), "*HighMod.esp\n");
    write(&root.join("profiles/UK/loadorder.txt"), "Skyrim.esm\nUpdate.esm\nDawnguard.esm\nHearthFires.esm\nDragonborn.esm\nHighMod.esp\n");
    write(&root.join("profiles/UK/settings.ini"), "[General]\nLocalSaves=true\nLocalSettings=true\nAutomaticArchiveInvalidation=false\n");
    write(&root.join("profiles/UK/saves/ManualSave.ess"), b"save");
    write(&root.join("profiles/Other/modlist.txt"), "+LowMod\n");
    write(&root.join("profiles/Other/plugins.txt"), "#\n");
    write(&root.join("profiles/Other/loadorder.txt"), "#\n");
    write(&root.join("profiles/Other/settings.ini"), "[General]\n");
    let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let ini = format!(
        "[General]\ngameName=Skyrim Special Edition\nselected_profile=UK\ngamePath={}\nversion=2.5.2\n\n[Settings]\nbase_directory={}\nlanguage=zh_CN\n\n[customExecutables]\nsize=2\n1\\title=SKSE\n1\\binary={}\n1\\arguments=-foo\n1\\workingDirectory={}\n2\\title=Pandora\n2\\binary={}\n2\\arguments=\n2\\workingDirectory={}\n",
        fwd(&game),
        fwd(&root),
        fwd(&tools.join("SKSE.exe")),
        fwd(&game),
        fwd(&tools.join("Pandora.exe")),
        fwd(&game)
    );
    write(&root.join("instance/SkyrimSE/MOSSC.ini"), ini.as_bytes());
    let settings = format!(
        "version = 1\nprofile = \"UK\"\nexecutable = \"SKSE\"\nmods_dir = \"{}\"\noverwrite_dir = \"{}\"\ninstance_ini = \"{}\"\n",
        fwd(&mods),
        fwd(&root.join("overwrite")),
        fwd(&root.join("instance/SkyrimSE/MOSSC.ini"))
    );
    write(&root.join("settings.toml"), settings.as_bytes());
    root
}

#[test]
fn separator_grouping_filters_mods_and_hides_non_mod_rows() {
    let root = fixture();
    let modlist = root.join("profiles/UK/modlist.txt");
    // 文件顺序为高优先级→低优先级，界面反转为低优先级在上。
    // 展示顺序：ExtraMod → 第二组_separator → DisabledMod → LowMod → 分组_separator → HighMod。
    write(
        &modlist,
        "+HighMod\n-分组_separator\n+LowMod\n-DisabledMod\n-第二组_separator\n-ExtraMod\n*DLC: Dawnguard.esm\n",
    );
    let svc = AppService::open(&root).unwrap();
    let state = svc.state();
    assert_eq!(
        available_mod_separators(state),
        vec![
            ModSeparatorGroup { name: "第二组_separator".to_string(), count: 2 },
            ModSeparatorGroup { name: "分组_separator".to_string(), count: 1 },
        ]
    );

    let names = |group: Option<&str>, q: &str| -> Vec<String> {
        build_mod_view_filtered(state, q, group)
            .iter()
            .map(|v| state.mods[v.row_idx].name.clone())
            .collect()
    };
    assert_eq!(
        names(Some("第二组_separator"), ""),
        vec!["第二组_separator", "DisabledMod", "LowMod"],
        "分组视图显示分组符本身及其展示顺序下方的普通模组"
    );
    assert_eq!(
        names(Some("分组_separator"), ""),
        vec!["分组_separator", "HighMod"]
    );
    assert_eq!(
        names(Some("第二组_separator"), "disabled"),
        vec!["DisabledMod"],
        "分组内仍可叠加搜索过滤"
    );
    assert!(names(Some("不存在的_separator"), "").is_empty());
    assert!(
        names(None, "")
            .iter()
            .any(|n| n == "Overwrite"),
        "全部分组视图保持 Overwrite 可见，分组视图不显示非托管项与 Overwrite"
    );
    assert!(!names(Some("第二组_separator"), "").iter().any(|n| n == "Overwrite"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn mod_view_filter_collapse_and_row_visual_semantics() {
    let root = fixture();
    let svc = AppService::open(&root).unwrap();
    let state = svc.state();
    // 未选中：不显示冲突关系
    let high = state.mods.iter().find(|m| m.name == "HighMod").unwrap();
    let low = state.mods.iter().find(|m| m.name == "LowMod").unwrap();
    assert_eq!(row_visual(None, state, low), RowVisual::default());
    // 选中 HighMod（覆盖 LowMod）：关系位 bit1 表示“选中模组覆盖其它行” → 其它行为“被覆盖”绿
    assert_eq!(row_visual(Some("HighMod"), state, high).wins, high.conflict_wins);
    let low_visual = row_visual(Some("HighMod"), state, low);
    assert_eq!(low_visual.relation, 1);
    assert!(low_visual.is_related);
    // 反向：选中被覆盖的 LowMod，则 HighMod 行为“覆盖”橙（bit2）
    let high_from_low = row_visual(Some("LowMod"), state, high);
    assert_eq!(high_from_low.relation, 2);
    assert!(high_from_low.is_related);
    // 未选中任何模组时筛选不显示冲突计数
    let all = build_mod_view(state, "");
    assert!(all.iter().any(|v| state.mods[v.row_idx].name == "Overwrite"));
    let filtered = build_mod_view(state, "high");
    assert_eq!(filtered.len(), 1);
    assert_eq!(state.mods[filtered[0].row_idx].name, "HighMod");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn separator_only_highlights_when_collapsed_and_a_related_mod_is_selected() {
    let root = fixture();
    let svc = AppService::open(&root).unwrap();
    let state = svc.state();
    let sep_idx = state
        .mods
        .iter()
        .position(|m| m.kind.is_separator())
        .expect("fixture 含分组_separator");
    // 折叠区内：DisabledMod / LowMod / HighMod；HighMod 覆盖 LowMod。
    assert_eq!(separator_child_count(state, sep_idx), 3, "母级应统计其下成员数量");
    // 未选中任何模组 → 不高亮。
    assert_eq!(separator_visual(None, state, sep_idx, true).relation, 0);
    // 展开状态 → 分组符本身不高亮（由内部模组行直接高亮）。
    assert_eq!(separator_visual(Some("HighMod"), state, sep_idx, false).relation, 0);
    assert_eq!(separator_visual(Some("LowMod"), state, sep_idx, false).relation, 0);
    // 折叠 + 选中 HighMod（覆盖折叠区内的 LowMod）→ 关系位 1（绿）。
    let v = separator_visual(Some("HighMod"), state, sep_idx, true);
    assert_eq!(v.relation, 1);
    assert!(v.highlighted());
    // 折叠 + 选中被覆盖的 LowMod → 关系位 2（橙）。
    let v = separator_visual(Some("LowMod"), state, sep_idx, true);
    assert_eq!(v.relation, 2);
    assert!(v.highlighted());
    // 折叠 + 选中与折叠区无覆盖关系的模组 → 不高亮。
    assert_eq!(separator_visual(Some("DisabledMod"), state, sep_idx, true).relation, 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn plugin_view_filters_by_name_and_source() {
    let root = fixture();
    let svc = AppService::open(&root).unwrap();
    let state = svc.state();
    let all = build_plugin_view(state, "", PluginGroup::All);
    assert_eq!(all.len(), state.plugins.len());
    let high = build_plugin_view(state, "highmod", PluginGroup::All);
    assert!(high.iter().all(|&i| state.plugins[i].name.to_lowercase().contains("highmod")));
    assert!(!high.is_empty());
    // 分组筛选与搜索叠加
    let from_mods = build_plugin_view(state, "", PluginGroup::FromMods);
    assert!(!from_mods.is_empty());
    assert!(from_mods
        .iter()
        .all(|&i| state.plugins[i].source_mod.is_some()));
    let forced = build_plugin_view(state, "", PluginGroup::Forced);
    assert_eq!(forced.len(), 5, "本体 5 个强制 master");
    assert!(forced.iter().all(|&i| state.plugins[i].forced));
    assert!(build_plugin_view(state, "", PluginGroup::GameBase)
        .iter()
        .all(|&i| state.plugins[i].source_mod.is_none() && !state.plugins[i].missing));
    let combined = build_plugin_view(state, "highmod", PluginGroup::FromMods);
    assert_eq!(combined, high);
    assert!(build_plugin_view(state, "highmod", PluginGroup::Forced).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn theme_and_language_select_items_include_installed_packages() {
    use crate::view::*;
    use mossc_app::{LanguagePackageInfo, ThemePackageInfo};
    use std::collections::BTreeMap;
    let _guard = crate::i18n::TEST_I18N_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let themes = vec![ThemePackageInfo {
        id: "ocean-night".into(),
        name: "深海夜色".into(),
        base: "dark".into(),
        colors: BTreeMap::new(),
        file_path: String::new(),
    }];
    let languages = vec![LanguagePackageInfo {
        id: "ja-custom".into(),
        name: "日本語".into(),
        translations: BTreeMap::new(),
        file_path: String::new(),
    }];
    crate::i18n::set_language("zh-CN");
    let items = theme_select_items(&themes);
    assert_eq!(items, vec!["蓝色", "紫色", "红色", "绿色", "深色", "深海夜色"]);
    assert_eq!(theme_code_from_label("紫色", &themes), "purple".to_string());
    assert_eq!(theme_code_from_label("红色", &themes), "red".to_string());
    assert_eq!(theme_code_from_label("绿色", &themes), "green".to_string());
    assert_eq!(theme_code_from_label("蓝色", &themes), "blue".to_string());
    assert_eq!(theme_code_from_label("浅色", &themes), "blue".to_string());
    assert_eq!(
        theme_code_from_label("深海夜色", &themes),
        "ocean-night".to_string()
    );
    assert_eq!(
        theme_label_for_code("ocean-night", &themes),
        "深海夜色".to_string()
    );
    assert_eq!(theme_code_from_label("深色", &themes), "dark".to_string());
    let lang_items = language_select_items(&languages);
    // 语言默认跟随系统（自动检测），下拉中保留已安装的外部语言包。
    assert_eq!(lang_items, vec!["跟随系统", "日本語"]);
    crate::i18n::set_language("en-US");
    assert_eq!(
        language_select_items(&languages),
        vec!["Follow system", "日本語"]
    );
    assert_eq!(language_label_for_code("auto", &languages), "Follow system");
    assert_eq!(language_label_for_code("zh-CN", &languages), "Follow system");
    assert_eq!(language_code_from_label("Follow system", &languages), "auto");
    assert_eq!(language_code_from_label("跟随系统", &languages), "auto");
    crate::i18n::set_language("zh-CN");
    assert_eq!(
        language_code_from_label("日本語", &languages),
        "ja-custom".to_string()
    );
    assert_eq!(
        language_label_for_code("ja-custom", &languages),
        "日本語".to_string()
    );
    // 索引换算不受语言翻译影响：即使下拉文字被外部语言包翻译（俄语等），索引仍映射回主题/语言代码。
    assert_eq!(theme_code_from_index(1, &themes).as_deref(), Some("purple"));
    assert_eq!(theme_code_from_index(4, &themes).as_deref(), Some("dark"));
    assert_eq!(theme_code_from_index(5, &themes).as_deref(), Some("ocean-night"));
    assert_eq!(theme_code_from_index(6, &themes), None);
    assert_eq!(language_code_from_index(0, &languages).as_deref(), Some("auto"));
    assert_eq!(language_code_from_index(1, &languages).as_deref(), Some("ja-custom"));
    assert_eq!(language_code_from_index(2, &languages), None);
}
