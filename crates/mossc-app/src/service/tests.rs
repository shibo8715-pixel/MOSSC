use super::*;
use crate::{is_critical_failure_message, is_fatal_exit_code};
use crate::model::ModKind;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(1);

mod history_tests;
mod install_tests;
mod agent_tests;

struct Fixture {
    root: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = mossc_vfs::remove_tree_fast(&self.root);
    }
}

fn tes4(flags: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(24);
    v.extend_from_slice(b"TES4");
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&flags.to_le_bytes());
    v.extend_from_slice(&[0u8; 12]);
    v
}

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

/// 带 TES4 头部子记录（HEDR + MAST）的最小插件文件，供前置/排序检查测试使用。
fn tes4_with_masters(flags: u32, masters: &[&str]) -> Vec<u8> {
    let sub = |sig: &[u8; 4], body: &[u8]| -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(sig);
        v.extend_from_slice(&(body.len() as u16).to_le_bytes());
        v.extend_from_slice(body);
        v
    };
    let mut payload = Vec::new();
    let mut hedr = Vec::new();
    hedr.extend_from_slice(&1.71f32.to_le_bytes());
    hedr.extend_from_slice(&1u32.to_le_bytes());
    hedr.extend_from_slice(&0u32.to_le_bytes());
    payload.extend(sub(b"HEDR", &hedr));
    for m in masters {
        let mut body = m.as_bytes().to_vec();
        body.push(0);
        payload.extend(sub(b"MAST", &body));
    }
    let mut v = Vec::with_capacity(24 + payload.len());
    v.extend_from_slice(b"TES4");
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(&flags.to_le_bytes());
    v.extend_from_slice(&[0u8; 12]);
    v.extend_from_slice(&payload);
    v
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn state_event(events: &[AppEvent]) -> &AppState {
    events
        .iter()
        .rev()
        .find_map(|e| match e {
            AppEvent::StateUpdated(s) => Some(s),
            _ => None,
        })
        .unwrap_or_else(|| panic!("事件中没有 StateUpdated：{events:?}"))
}

fn profile_event(events: &[AppEvent]) -> &ProfileManagerData {
    events
        .iter()
        .rev()
        .find_map(|e| match e {
            AppEvent::ProfileManager(d) => Some(d),
            _ => None,
        })
        .unwrap_or_else(|| panic!("事件中没有 ProfileManager：{events:?}"))
}

fn instance_event(events: &[AppEvent]) -> &InstanceManagerData {
    events
        .iter()
        .rev()
        .find_map(|e| match e {
            AppEvent::InstanceManager(d) => Some(d),
            _ => None,
        })
        .unwrap_or_else(|| panic!("事件中没有 InstanceManager：{events:?}"))
}

fn error_text(events: &[AppEvent]) -> String {
    events
        .iter()
        .find_map(|e| match e {
            AppEvent::Error(m) => Some(m.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("事件中没有 Error：{events:?}"))
}

impl Fixture {
    fn new() -> Self {
        let id = NEXT_FIXTURE.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "mossc-app-fixture-{}-{}-{}",
            std::process::id(),
            id,
            now_nanos()
        ));
        let _ = mossc_vfs::remove_tree_fast(&root);
        fs::create_dir_all(&root).unwrap();
        let f = Self { root };
        let fwd = |p: &Path| normalize_windows_path_str(&p.to_string_lossy());

        // 根设置 / 目录
        let settings = LauncherSettings {
            version: 1,
            profile: "UK".into(),
            executable: "SKSE".into(),
            mods_dir: fwd(&f.root.join("Mod/mods")),
            ..LauncherSettings::default()
        };
        LauncherSettings::save(&f.root, &settings).unwrap();
        fs::create_dir_all(f.root.join("profiles/UK/saves")).unwrap();
        fs::create_dir_all(f.root.join("profiles/Other/saves")).unwrap();
        fs::create_dir_all(f.root.join("game/Data")).unwrap();
        fs::create_dir_all(f.root.join("Tools")).unwrap();
        fs::create_dir_all(f.root.join("downloads")).unwrap();
        fs::create_dir_all(f.root.join("instance/SkyrimSE")).unwrap();

        // 游戏 Data：5 个本体 master（最小合法 TES4 头）+ 普通数据文件
        for m in [
            "Skyrim.esm",
            "Update.esm",
            "Dawnguard.esm",
            "HearthFires.esm",
            "Dragonborn.esm",
        ] {
            write_file(&f.root.join("game/Data").join(m), &tes4(1));
        }
        write_file(&f.root.join("game/Data/DataFile.txt"), b"data");

        // 可执行程序与实例配置
        write_file(&f.root.join("Tools/SKSE.exe"), b"fake");
        write_file(&f.root.join("Tools/Pandora.exe"), b"fake");
        write_file(&f.root.join("game/SkyrimSE.exe"), b"fake game exe");
        let game = fwd(&f.root.join("game"));
        // 夹具沿用共享数据根布局：profile/mods 等由根目录管理，mods_dir 由 settings 指定。
        let base = fwd(&f.root);
        let skse = fwd(&f.root.join("Tools/SKSE.exe"));
        let pandora = fwd(&f.root.join("Tools/Pandora.exe"));
        let ini = format!(
            "[General]\ngameName=Skyrim Special Edition\nselected_profile=UK\ngamePath={game}\nversion=2.5.2\n\n[Settings]\nbase_directory={base}\nlanguage=zh_CN\n\n[customExecutables]\nsize=2\n1\\title=SKSE\n1\\binary={skse}\n1\\arguments=-foo\n1\\workingDirectory={game}\n2\\title=Pandora\n2\\binary={pandora}\n2\\arguments=\n2\\workingDirectory={game}\n"
        );
        write_file(
            &f.root.join("instance/SkyrimSE/MOSSC.ini"),
            ini.as_bytes(),
        );

        // 模组目录
        let mods = f.root.join("Mod/mods");
        write_file(&mods.join("LowMod/textures/a.dds"), b"low");
        write_file(
            &mods.join("LowMod/meta.ini"),
            b"[General]\nversion=1.0\nnotes=low notes\n",
        );
        write_file(&mods.join("HighMod/Textures/A.dds"), b"high");
        write_file(&mods.join("HighMod/HighMod.esp"), &tes4(0));
        write_file(
            &mods.join("HighMod/meta.ini"),
            b"[General]\nversion=high1\nnotes=high\n",
        );
        write_file(&mods.join("DisabledMod/Disabled.txt"), b"disabled");
        write_file(&mods.join("ExtraMod/Extra.txt"), b"extra");
        write_file(&mods.join("T06-Pandora Output/out.txt"), b"out");
        write_file(&mods.join("OtherMod/Other.txt"), b"other");

        // UK profile 文本文件
        let uk = f.root.join("profiles/UK");
        write_file(
            &uk.join("modlist.txt"),
            b"# modlist\n+HighMod\n+LowMod\n-DisabledMod\n-\xe5\x88\x86\xe7\xbb\x84_separator\n-ExtraMod\n*DLC: Dawnguard.esm\n",
        );
        write_file(
            &uk.join("plugins.txt"),
            b"# plugins\n*HighMod.esp\nDisabledPlugin.esp\n",
        );
        write_file(
            &uk.join("loadorder.txt"),
            b"# loadorder\nSkyrim.esm\nUpdate.esm\nDawnguard.esm\nHearthFires.esm\nDragonborn.esm\nHighMod.esp\nDisabledPlugin.esp\n",
        );
        write_file(
            &uk.join("settings.ini"),
            b"[General]\nLocalSaves=true\nLocalSettings=true\nAutomaticArchiveInvalidation=false\n",
        );
        write_file(&uk.join("saves/ManualSave.ess"), b"save1");
        write_file(&uk.join("Skyrim.ini"), b"");
        write_file(&uk.join("SkyrimPrefs.ini"), b"");
        write_file(&uk.join("SkyrimCustom.ini"), b"");

        // Other profile
        let other = f.root.join("profiles/Other");
        write_file(&other.join("modlist.txt"), b"# other\n-OtherMod\n");
        write_file(&other.join("plugins.txt"), b"#\n");
        write_file(&other.join("loadorder.txt"), b"#\n");
        write_file(&other.join("settings.ini"), b"[General]\n");
        write_file(&other.join("saves/existing.ess"), b"other");

        // Overwrite / 下载
        write_file(&f.root.join("overwrite/test.txt"), b"ow");
        write_file(&f.root.join("downloads/foo.zip"), b"zip");
        write_file(&f.root.join("downloads/bar/readme.txt"), b"r");
        fs::create_dir_all(f.root.join("save_backups")).unwrap();
        f
    }

    fn open(&self) -> AppService {
        AppService::open(&self.root).expect("打开 AppService 失败")
    }

    fn uk(&self) -> PathBuf {
        self.root.join("profiles/UK")
    }

    }

fn mod_id(state: &AppState, name: &str) -> i64 {
    state
        .mods
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("找不到模组行：{name}"))
        .id
}

#[test]
fn open_builds_baseline_state() {
    let f = Fixture::new();
    let svc = f.open();
    let s = svc.state();
    assert_eq!(s.profile_name, "UK");
    assert_eq!(s.stats.total, 6);
    assert_eq!(s.stats.enabled, 2);
    assert_eq!(s.stats.disabled, 2);
    assert_eq!(s.stats.separators, 1);
    assert_eq!(s.stats.unmanaged, 1);
    assert_eq!(s.mod_active_count, 2);
    assert_eq!(s.mods.len(), 7);
    let ow = s.mods.last().unwrap();
    assert_eq!(ow.id, -1);
    assert_eq!(ow.name, "Overwrite");
    assert_eq!(ow.priority, -1);
    assert_eq!(ow.kind, ModKind::Overwrite);
    // 显示顺序：最低优先级在上、最高优先级在下；Overwrite 固定末尾
    assert_eq!(s.mods[0].kind, ModKind::Unmanaged);
    assert_eq!(s.mods[0].priority, 1);
    assert!(
        s.mods[..s.mods.len() - 1]
            .windows(2)
            .all(|w| w[0].priority <= w[1].priority),
        "模组列表应按优先级升序默认排序"
    );
    assert!(
        s.plugins.windows(2).all(|w| w[0].order < w[1].order),
        "ESP 列表应按加载顺序（优先级）默认排序"
    );
    let high = s.mods.iter().find(|m| m.name == "HighMod").unwrap();
    assert_eq!(high.priority, 6);
    assert!(high.dir_exists);
    let low = s.mods.iter().find(|m| m.name == "LowMod").unwrap();
    assert!(low.detail.contains("版本 1.0"));
    assert!(low.detail.contains("低") || low.detail.contains("low notes"));

    assert_eq!(s.plugins.len(), 7);
    assert_eq!(s.plugin_stats.total, 7);
    assert_eq!(s.plugin_stats.effective_active, 6);
    assert_eq!(s.plugins.len(), 7);
    assert_eq!(s.plugin_active_count, 6);
    let high_plugin = s.plugin_by_name("HighMod.esp").unwrap();
    assert!(high_plugin.active);
    assert_eq!(high_plugin.source_mod.as_deref(), Some("HighMod"));
    assert!(s.plugin_by_name("DisabledPlugin.esp").unwrap().missing);
    assert!(s.plugin_by_name("Skyrim.esm").unwrap().forced_load);

    // 冲突：HighMod 覆盖 LowMod 的同名（不区分大小写）贴图；唯一文件：HighMod.esp + overwrite/test.txt
    assert_eq!(s.conflict_files, 1);
    assert_eq!(s.conflict_unique_files, 2);
    assert_eq!(s.conflict_relation("HighMod", "LowMod"), 1);
    assert_eq!(s.conflict_relation("LowMod", "HighMod"), 2);
    let high_row = s.mods.iter().find(|m| m.name == "HighMod").unwrap();
    assert_eq!(high_row.conflict_wins, 1);
    let low_row = s.mods.iter().find(|m| m.name == "LowMod").unwrap();
    assert_eq!(low_row.conflict_loses, 1);
    assert_eq!(s.warning_count, 0);
    assert!(s.diagnostics.iter().any(|l| l.starts_with("冲突：")));

    assert_eq!(s.executables.len(), 2);
    assert_eq!(s.selected_executable, Some(0));
    assert_eq!(s.selected_executable_title, "SKSE");
    assert_eq!(s.downloads.len(), 2);
    assert_eq!(s.saves.len(), 1);
    assert_eq!(s.save_backups.len(), 0);
    assert!(s.data_entries[0].name.starts_with("Overwrite"));
    assert!(s.data_entries[0].detail.contains("1 个文件"));
    assert_eq!(s.phase, Phase::Editing);
}

#[test]
fn refresh_external_changes_and_no_write() {
    let f = Fixture::new();
    let mut svc = f.open();
    let before = fs::read(f.uk().join("modlist.txt")).unwrap();
    // 外部新增模组并修改 modlist
    write_file(&f.root.join("Mod/mods/NewMod/new.dds"), b"new");
    let mut text = String::from_utf8(before.clone()).unwrap();
    text.push_str("+NewMod\n");
    fs::write(f.uk().join("modlist.txt"), text.as_bytes()).unwrap();
    let events = svc.handle_command(AppCommand::Refresh);
    let s = state_event(&events);
    assert_eq!(s.stats.enabled, 3);
    assert!(s.mods.iter().any(|m| m.name == "NewMod"));
    assert!(
        s.scan_elapsed_ms.is_some_and(|ms| ms >= 0.0),
        "刷新后应重新扫描并显示扫描耗时：{:?}",
        s.scan_elapsed_ms
    );
    assert!(fs::read(f.uk().join("modlist.txt")).unwrap() != before);
    assert!(!f.uk().join("modlist.txt.autosave").exists(), "Refresh 不得写盘");
    assert_eq!(svc.task_queue_stats().generation, 2);
}

#[test]
fn toggle_and_move_mod_with_incremental_cache() {
    let f = Fixture::new();
    let mut svc = f.open();
    assert_eq!(svc.caches.dir_scans.len(), 3);
    // 启用 DisabledMod
    let disabled_id = mod_id(svc.state(), "DisabledMod");
    let events = svc.handle_command(AppCommand::ToggleMod(disabled_id));
    let s = state_event(&events);
    assert_eq!(s.stats.enabled, 3);
    assert_eq!(s.stats.disabled, 1);
    assert!(s.mods.iter().find(|m| m.name == "DisabledMod").unwrap().active);
    assert!(read_text(&f.uk().join("modlist.txt")).contains("+DisabledMod"));
    assert!(f.uk().join("modlist.txt.autosave").exists());
    assert_eq!(svc.caches.dir_scans.len(), 4, "新增启用层只补扫该层");
    // 再禁用
    let events = svc.handle_command(AppCommand::ToggleMod(disabled_id));
    assert_eq!(state_event(&events).stats.disabled, 2);
    assert_eq!(svc.caches.dir_scans.len(), 4, "禁用层不重复扫描");

    // 拖拽排序（显示 id）：Low 从 id4 移到 id1
    let low_id = mod_id(svc.state(), "LowMod");
    let extra_id = mod_id(svc.state(), "ExtraMod");
    let events = svc.handle_command(AppCommand::MoveMod { from: low_id, to: extra_id });
    let s = state_event(&events);
    let low = s.mods.iter().find(|m| m.name == "LowMod").unwrap();
    assert_eq!(low.priority, 2);
    assert_eq!(svc.caches.dir_scans.len(), 4, "排序不应重新扫描目录");
    assert_eq!(s.conflict_relation("HighMod", "LowMod"), 1);

    // 非托管不可移动；Overwrite 不可移动
    let unmanaged = s.mods.iter().find(|m| m.kind == ModKind::Unmanaged).unwrap().id;
    let err = error_text(&svc.handle_command(AppCommand::MoveMod { from: unmanaged, to: 1 }));
    assert!(err.contains("非托管"), "{err}");
    let err = error_text(&svc.handle_command(AppCommand::MoveMod { from: -1, to: 1 }));
    assert!(err.contains("Overwrite") || err.contains("拖拽"), "{err}");
    // 非普通模组不可启停
    assert!(error_text(&svc.handle_command(AppCommand::ToggleMod(-1))).contains("Overwrite"));
    assert!(error_text(&svc.handle_command(AppCommand::ToggleMod(unmanaged))).contains("非托管"));
}

#[test]
fn separator_session_and_crud() {
    let f = Fixture::new();
    let mut svc = f.open();
    let sep_id = svc
        .state()
        .mods
        .iter()
        .find(|m| m.kind.is_separator())
        .unwrap()
        .id;
    let disk_before = fs::read(f.uk().join("modlist.txt")).unwrap();
    // 折叠只改会话，不写盘
    let events = svc.handle_command(AppCommand::ToggleSeparator(sep_id));
    let s = state_event(&events);
    let sep = s.mods.iter().find(|m| m.id == sep_id).unwrap();
    assert_eq!(sep.kind, ModKind::SeparatorCollapsed);
    assert!(sep.collapsed);
    assert_eq!(fs::read(f.uk().join("modlist.txt")).unwrap(), disk_before);
    // 展开
    let s = state_event(&svc.handle_command(AppCommand::ToggleSeparator(sep_id))).clone();
    assert_eq!(s.mods.iter().find(|m| m.id == sep_id).unwrap().kind, ModKind::SeparatorExpanded);

    // 新建分组符：创建为空分组并放到界面最底部（Overwrite 之前），不会收纳已有模组。
    let events = svc.handle_command(AppCommand::CreateSeparator("新组".into()));
    let s = state_event(&events).clone();
    let new_sep = s.mods.iter().find(|m| m.name == "新组_separator").expect("新分组符");
    assert_eq!(new_sep.id, s.mods.len() as i64 - 2);
    assert_eq!(new_sep.kind, ModKind::SeparatorExpanded);
    assert_eq!(
        s.mods.last().map(|m| m.kind),
        Some(ModKind::Overwrite),
        "新建空分组符应位于 Overwrite 之前"
    );
    assert!(
        s.mods
            .iter()
            .skip_while(|m| m.id != new_sep.id)
            .skip(1)
            .all(|m| m.kind == ModKind::Overwrite),
        "新建分组应为空，不得自动收纳已有模组"
    );
    assert!(read_text(&f.uk().join("modlist.txt")).contains("-新组_separator"));
    let sep_dir = f.root.join("Mod/mods").join("新组_separator");
    assert!(sep_dir.is_dir(), "新建分组符应创建占位目录");
    let sep_meta = fs::read(sep_dir.join("meta.ini")).expect("占位目录应包含 meta.ini");
    assert_eq!(
        sep_meta,
        b"[General]\r\nmodid=0\r\nversion=\r\nnewestVersion=\r\ncategory=0\r\ninstallationFile=\r\n\r\n[installedFiles]\r\nsize=0\r\n",
        "分隔符 meta.ini 应与原 MO2 占位模板一致"
    );
    let new_id = new_sep.id;
    // 重命名：占位目录与 meta.ini 一起改名。
    let events = svc.handle_command(AppCommand::RenameSeparator { id: new_id, name: "改名".into() });
    let s = state_event(&events).clone();
    assert!(s.mods.iter().any(|m| m.name == "改名_separator"));
    assert!(!sep_dir.exists(), "重命名后旧占位目录不应残留");
    let renamed_sep_dir = f.root.join("Mod/mods").join("改名_separator");
    assert!(renamed_sep_dir.join("meta.ini").is_file(), "重命名后占位目录应含 meta.ini");
    // 非分组符不可重命名/折叠/移除
    let low_id = mod_id(&s, "LowMod");
    assert!(error_text(&svc.handle_command(AppCommand::RenameSeparator { id: low_id, name: "x".into() })).contains("分组符"));
    assert!(error_text(&svc.handle_command(AppCommand::ToggleSeparator(low_id))).contains("分组符"));
    assert!(error_text(&svc.handle_command(AppCommand::RemoveSeparator(low_id))).contains("分组符"));
    // 移除：列表行与占位目录一起移除。
    let events = svc.handle_command(AppCommand::RemoveSeparator(new_id));
    let s = state_event(&events);
    assert!(!s.mods.iter().any(|m| m.name == "改名_separator"));
    assert!(!renamed_sep_dir.exists(), "移除分组符应同步移除占位目录");
    assert_eq!(s.stats.separators, 1);
    assert!(error_text(&svc.handle_command(AppCommand::CreateSeparator("".into()))).len() > 0);
}

#[test]
fn meta_load_save_and_cache_invalidation() {
    let f = Fixture::new();
    let mut svc = f.open();
    let low_id = mod_id(svc.state(), "LowMod");
    let high_id = mod_id(svc.state(), "HighMod");
    // LoadMeta
    let events = svc.handle_command(AppCommand::LoadMeta(low_id));
    match &events[0] {
        AppEvent::MetaEditor { id, name, version, notes } => {
            assert_eq!(*id, low_id);
            assert_eq!(name, "LowMod");
            assert_eq!(version, "1.0");
            assert_eq!(notes, "low notes");
        }
        other => panic!("expected MetaEditor, got {other:?}"),
    }
    // 外部改 HighMod meta，但不失效缓存
    write_file(
        &f.root.join("Mod/mods/HighMod/meta.ini"),
        b"[General]\nversion=high2\nnotes=high2\n",
    );
    // SaveMeta LowMod
    let events = svc.handle_command(AppCommand::SaveMeta {
        id: low_id,
        version: "2.0".into(),
        notes: "changed notes".into(),
    });
    let s = state_event(&events);
    let low = s.mods.iter().find(|m| m.name == "LowMod").unwrap();
    assert!(low.detail.contains("版本 2.0"), "{}", low.detail);
    assert!(low.detail.contains("changed notes"), "{}", low.detail);
    let saved = read_text(&f.root.join("Mod/mods/LowMod/meta.ini"));
    assert!(saved.contains("version = 2.0") || saved.contains("version=2.0"), "{saved}");
    assert!(f.root.join("Mod/mods/LowMod/meta.ini.autosave").exists());
    // HighMod 的 meta 缓存应仍命中旧值 high1（只失效 LowMod）
    let high = s.mods.iter().find(|m| m.name == "HighMod").unwrap();
    assert!(high.detail.contains("版本 high1"), "{}", high.detail);
    // 再次保存相同内容 → 未修改，不写盘
    let mtime_before = fs::metadata(f.root.join("Mod/mods/LowMod/meta.ini")).unwrap().modified().unwrap();
    let events = svc.handle_command(AppCommand::SaveMeta {
        id: low_id,
        version: "2.0".into(),
        notes: "changed notes".into(),
    });
    assert!(matches!(&events[0], AppEvent::Status(s) if s.contains("未修改")));
    let mtime_after = fs::metadata(f.root.join("Mod/mods/LowMod/meta.ini")).unwrap().modified().unwrap();
    assert_eq!(mtime_before, mtime_after);
    // Refresh 后 HighMod 读到 high2
    let s = state_event(&svc.handle_command(AppCommand::Refresh)).clone();
    assert!(s.mods.iter().find(|m| m.name == "HighMod").unwrap().detail.contains("版本 high2"));
    // Overwrite / 分组符不支持 meta
    assert!(error_text(&svc.handle_command(AppCommand::LoadMeta(-1))).contains("Overwrite"));
    let sep_id = s.mods.iter().find(|m| m.kind.is_separator()).unwrap().id;
    assert!(error_text(&svc.handle_command(AppCommand::LoadMeta(sep_id))).contains("不支持"));
    let _ = high_id;
}

#[test]
fn toggle_and_move_plugin() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 停用 HighMod.esp
    let events = svc.handle_command(AppCommand::TogglePlugin("HighMod.esp".into()));
    let s = state_event(&events);
    assert!(!s.plugin_by_name("HighMod.esp").unwrap().active);
    assert_eq!(s.plugin_stats.effective_active, 5);
    let ptxt = read_text(&f.uk().join("plugins.txt"));
    assert!(ptxt.lines().any(|l| l.trim() == "HighMod.esp"), "{ptxt}");
    assert!(f.uk().join("plugins.txt.autosave").exists());
    // 重新启用
    let s = state_event(&svc.handle_command(AppCommand::TogglePlugin("HighMod.esp".into()))).clone();
    assert!(s.plugin_by_name("HighMod.esp").unwrap().active);
    // 强制本体 master 不可停用
    let err = error_text(&svc.handle_command(AppCommand::TogglePlugin("Skyrim.esm".into())));
    assert!(err.contains("强制"), "{err}");
    assert!(error_text(&svc.handle_command(AppCommand::TogglePlugin("不存在.esp".into()))).contains("找不到"));
    // 移动插件：把 HighMod.esp 移到 DisabledPlugin.esp 之后
    let from = s.plugins.iter().position(|p| p.name == "HighMod.esp").unwrap();
    let to = s.plugins.iter().position(|p| p.name == "DisabledPlugin.esp").unwrap();
    let events = svc.handle_command(AppCommand::MovePlugin { from, to });
    let s = state_event(&events);
    let p_high = s.plugins.iter().position(|p| p.name == "HighMod.esp").unwrap();
    let p_dis = s.plugins.iter().position(|p| p.name == "DisabledPlugin.esp").unwrap();
    assert!(p_high > p_dis, "HighMod.esp 应排在 DisabledPlugin.esp 之后");
    let lo = read_text(&f.uk().join("loadorder.txt"));
    assert!(lo.find("HighMod.esp").unwrap() > lo.find("DisabledPlugin.esp").unwrap(), "{lo}");
    assert!(f.uk().join("loadorder.txt.autosave").exists());
    // 本体 master 不可移动
    let err = error_text(&svc.handle_command(AppCommand::MovePlugin { from: 0, to: 3 }));
    assert!(err.contains("强制") || err.to_ascii_lowercase().contains("master"), "{err}");
    // 越界
    assert!(error_text(&svc.handle_command(AppCommand::MovePlugin { from: 999, to: 0 })).len() > 0);
}

#[test]
fn executable_editor_and_settings_roundtrip() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 选择 Pandora 并保存 settings.toml
    let events = svc.handle_command(AppCommand::SelectExecutable(1));
    let s = state_event(&events);
    assert_eq!(s.selected_executable, Some(1));
    assert_eq!(s.selected_executable_title, "Pandora");
    let st = read_text(&f.root.join("settings.toml"));
    assert!(st.contains("executable = \"Pandora\""), "{st}");
    assert!(f.root.join("settings.toml.autosave").exists());

    // 加载编辑框
    let events = svc.handle_command(AppCommand::LoadExecutableEditor(1));
    match &events[0] {
        AppEvent::ExecutableEditor(data) => {
            assert_eq!(data.index, Some(1));
            assert_eq!(data.title, "Pandora");
            assert_eq!(data.output_mod, None);
            assert!(data.binary.ends_with("Tools/Pandora.exe"), "{}", data.binary);
        }
        other => panic!("expected ExecutableEditor, got {other:?}"),
    }
    // 保存：改名 + 输出模组
    let pandora_bin = normalize_windows_path_str(
        &f.root.join("Tools/Pandora.exe").to_string_lossy(),
    );
    let game_dir = normalize_windows_path_str(&f.root.join("game").to_string_lossy());
    let events = svc.handle_command(AppCommand::SaveExecutable {
        index: 1,
        title: "PandoraX".into(),
        binary: pandora_bin.clone(),
        arguments: "-out".into(),
        working_directory: game_dir.clone(),
        output_mod: Some("T06-Pandora Output".into()),
    });
    let s = state_event(&events);
    assert_eq!(s.selected_executable_title, "PandoraX");
    assert_eq!(s.executables[1].title, "PandoraX");
    assert_eq!(s.executables[1].arguments, "-out");
    assert_eq!(s.custom_overwrites.get("PandoraX").map(String::as_str), Some("T06-Pandora Output"));
    assert!(read_text(&f.root.join("settings.toml")).contains("executable = \"PandoraX\""));
    assert!(f.root.join("instance/SkyrimSE/MOSSC.ini.autosave").exists());
    let ini = read_text(&f.root.join("instance/SkyrimSE/MOSSC.ini"));
    assert!(ini.contains("PandoraX"), "{ini}");
    assert!(ini.contains("-out"), "{ini}");
    let parsed = ProfileSettingsFile::parse(&fs::read(f.uk().join("settings.ini")).unwrap()).unwrap();
    assert_eq!(parsed.custom_overwrite_for("PandoraX").as_deref(), Some("T06-Pandora Output"));

    // 不存在的输出模组：报错且不写盘
    let before_ini = fs::read(f.root.join("instance/SkyrimSE/MOSSC.ini")).unwrap();
    let err = error_text(&svc.handle_command(AppCommand::SaveExecutable {
        index: 1,
        title: "PandoraY".into(),
        binary: pandora_bin.clone(),
        arguments: "".into(),
        working_directory: game_dir.clone(),
        output_mod: Some("NoSuchMod".into()),
    }));
    assert!(err.contains("不存在"), "{err}");
    assert_eq!(fs::read(f.root.join("instance/SkyrimSE/MOSSC.ini")).unwrap(), before_ini);
    // 重名 / 空标题 / 越界
    assert!(error_text(&svc.handle_command(AppCommand::SaveExecutable {
        index: 1,
        title: "SKSE".into(),
        binary: pandora_bin.clone(),
        arguments: "".into(),
        working_directory: game_dir.clone(),
        output_mod: None,
    })).contains("同名"));
    assert!(error_text(&svc.handle_command(AppCommand::SaveExecutable {
        index: 1,
        title: "  ".into(),
        binary: pandora_bin.clone(),
        arguments: "".into(),
        working_directory: game_dir.clone(),
        output_mod: None,
    })).contains("标题"));
    assert!(error_text(&svc.handle_command(AppCommand::LoadExecutableEditor(99))).contains("无效"));

    // 清除输出模组 + 再次改名（选中项跟随）
    let events = svc.handle_command(AppCommand::SaveExecutable {
        index: 1,
        title: "PandoraZ".into(),
        binary: pandora_bin.clone(),
        arguments: "".into(),
        working_directory: game_dir.clone(),
        output_mod: None,
    });
    let s = state_event(&events);
    assert!(s.custom_overwrites.is_empty());
    assert_eq!(s.selected_executable_title, "PandoraZ");
    assert!(read_text(&f.root.join("settings.toml")).contains("executable = \"PandoraZ\""));
    let parsed = ProfileSettingsFile::parse(&fs::read(f.uk().join("settings.ini")).unwrap()).unwrap();
    assert_eq!(parsed.custom_overwrite_for("PandoraZ"), None);
}

#[test]
fn create_mod_creates_folder_and_modlist_entry() {
    let f = Fixture::new();
    let mut svc = f.open();
    let before_enabled = svc.state().stats.enabled;
    let events = svc.handle_command(AppCommand::CreateMod {
        name: "BrandNewMod".into(),
    });
    let s = state_event(&events);
    let m = s.mods.iter().find(|m| m.name == "BrandNewMod").expect("新模组应出现在列表");
    assert!(m.active, "新模组默认启用");
    assert!(m.dir_exists);
    assert_eq!(s.stats.enabled, before_enabled + 1);
    assert!(f.root.join("Mod/mods/BrandNewMod").is_dir());
    assert!(read_text(&f.uk().join("modlist.txt")).contains("+BrandNewMod"));
    // 重复名 / 路径穿越 / 保留名 / 分组符后缀均拒绝且不写盘
    let disk_before = fs::read(f.uk().join("modlist.txt")).unwrap();
    for bad in ["", "BrandNewMod", "LowMod", "../evil", "a/b", "Overwrite", "x_separator"] {
        let events = svc.handle_command(AppCommand::CreateMod { name: bad.into() });
        assert!(
            events.iter().any(|e| matches!(e, AppEvent::Error(_))),
            "应拒绝 {bad:?}：{events:?}"
        );
    }
    assert_eq!(fs::read(f.uk().join("modlist.txt")).unwrap(), disk_before);
    assert!(!f.root.join("Mod/mods/BrandNewMod2").exists());
}

#[test]
fn launch_directly_without_confirm_and_rejects_invalid_pe() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 没有待启动计划
    assert!(error_text(&svc.handle_command(AppCommand::LaunchConfirmed)).contains("没有等待确认"));
    // Run 直接进入启动链路，不再返回 LaunchConfirm；fixture 的 fake exe 在创建 USVFS 前被 PE 校验拦截
    let events = svc.handle_command(AppCommand::Run);
    assert!(
        events.iter().all(|e| !matches!(e, AppEvent::LaunchConfirm(_))),
        "不应再弹启动确认事件：{events:?}"
    );
    let err = error_text(&events);
    assert!(err.contains("不是有效的 Windows"), "{err}");
    assert_eq!(svc.phase(), Phase::Editing);
    assert!(svc.vfs.worker.is_none(), "校验失败不得加载 USVFS");
    assert!(svc.pending_launch.is_none());

    // 安全拒绝：管理器自身与代理进程（在生成计划前拒绝）
    let skse_bin = normalize_windows_path_str(&f.root.join("Tools/SKSE.exe").to_string_lossy());
    let game_dir = normalize_windows_path_str(&f.root.join("game").to_string_lossy());
    let events = svc.handle_command(AppCommand::SaveExecutable {
        index: 0,
        title: "SKSE".into(),
        binary: "D:/GameRoot/OldManager/ModOrganizer.exe".into(),
        arguments: "".into(),
        working_directory: game_dir.clone(),
        output_mod: None,
    });
    assert!(state_event(&events).selected_executable_title == "SKSE");
    let events = svc.handle_command(AppCommand::Run);
    let err = error_text(&events);
    assert!(err.contains("安全"), "{err}");
    assert_eq!(svc.phase(), Phase::Editing);
    assert!(svc.vfs.worker.is_none());
    // 改回正常路径（fixture 仍是 fake 字节，不会真正启动进程）
    let events = svc.handle_command(AppCommand::SaveExecutable {
        index: 0,
        title: "SKSE".into(),
        binary: skse_bin,
        arguments: "-foo".into(),
        working_directory: game_dir,
        output_mod: None,
    });
    assert!(state_event(&events).selected_executable_title == "SKSE");
}

#[test]
fn launch_diagnostics_without_session() {
    let f = Fixture::new();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::RequestLaunchDiagnostics);
    let text = match &events[0] {
        AppEvent::LaunchDiagnostics(t) => t.clone(),
        other => panic!("expected LaunchDiagnostics, got {other:?}"),
    };
    assert!(text.contains("启动链路"), "{text}");
    assert!(text.contains("当前程序：SKSE"), "{text}");
    assert!(text.contains("尚未建立 USVFS 会话"), "{text}");
    assert!(text.contains("日志路径"), "{text}");
    assert!(svc.vfs.worker.is_none(), "诊断不得创建 VFS 会话");
}

#[test]
fn clean_overwrite_and_delete_download() {
    let f = Fixture::new();
    let mut svc = f.open();
    assert!(f.root.join("overwrite/test.txt").exists());
    let events = svc.handle_command(AppCommand::CleanOverwrite);
    let s = state_event(&events);
    assert!(f.root.join("overwrite").is_dir(), "Overwrite 目录本身保留");
    assert_eq!(fs::read_dir(f.root.join("overwrite")).unwrap().count(), 0);
    assert!(s.data_entries[0].detail.contains("0 个文件"), "{}", s.data_entries[0].detail);
    assert!(s.mods.iter().find(|m| m.id == -1).unwrap().dir_exists);

    // 目录不存在时给出明确提示
    fs::remove_dir(f.root.join("overwrite")).unwrap();
    let events = svc.handle_command(AppCommand::CleanOverwrite);
    assert!(state_event(&events)
        .mods
        .iter()
        .find(|m| m.id == -1)
        .unwrap()
        .detail
        .contains("缺失"));

    // 删除下载项：文件直接删除，不再移入 downloads_trash。
    let events = svc.handle_command(AppCommand::DeleteDownload("foo.zip".into()));
    let s = state_event(&events);
    assert!(!f.root.join("downloads/foo.zip").exists());
    assert!(!f.root.join("downloads_trash").exists());
    assert!(s.downloads.iter().all(|r| r.name != "foo.zip"));
    // 同名文件再次写入后仍可正常删除。
    write_file(&f.root.join("downloads/foo.zip"), b"zip2");
    let _ = svc.handle_command(AppCommand::DeleteDownload("foo.zip".into()));
    assert!(!f.root.join("downloads/foo.zip").exists());
    // 目录下载项递归删除。
    let _ = svc.handle_command(AppCommand::DeleteDownload("bar".into()));
    assert!(!f.root.join("downloads/bar").exists());
    // 拒绝路径穿越 / 不存在
    assert!(error_text(&svc.handle_command(AppCommand::DeleteDownload("../evil".into()))).contains("不合法"));
    assert!(error_text(&svc.handle_command(AppCommand::DeleteDownload("nope.zip".into()))).contains("不存在"));
}

#[test]
fn saves_backup_and_restore() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 备份
    let events = svc.handle_command(AppCommand::BackupSaves);
    let s = state_event(&events);
    assert_eq!(s.save_backups.len(), 1);
    assert!(s.save_backups[0].name.starts_with("UK-"));
    assert!(s.save_backups[0].detail.contains("1 个存档"));
    let backup_name = s.save_backups[0].name.clone();
    let backup_dir = f.root.join("save_backups").join(&backup_name);
    assert_eq!(fs::read(backup_dir.join("ManualSave.ess")).unwrap(), b"save1");

    // 修改备份内容并添加仅备份存在的存档，同时保留当前其它存档
    fs::write(backup_dir.join("ManualSave.ess"), b"old").unwrap();
    fs::write(backup_dir.join("BackupOnly.ess"), b"bonly").unwrap();
    fs::write(f.uk().join("saves/KeepMe.ess"), b"keep").unwrap();
    let events = svc.handle_command(AppCommand::RestoreSaveBackup(backup_name.clone()));
    let s = state_event(&events);
    assert_eq!(fs::read(f.uk().join("saves/ManualSave.ess")).unwrap(), b"old");
    assert_eq!(fs::read(f.uk().join("saves/BackupOnly.ess")).unwrap(), b"bonly");
    assert_eq!(fs::read(f.uk().join("saves/KeepMe.ess")).unwrap(), b"keep");
    assert!(s.saves.iter().any(|r| r.name == "KeepMe.ess"));
    assert!(s.save_backups.iter().any(|r| r.name.contains("还原前")), "{:?}", s.save_backups);
    let safety = s.save_backups.iter().find(|r| r.name.contains("还原前")).unwrap();
    assert_eq!(
        fs::read(f.root.join("save_backups").join(&safety.name).join("ManualSave.ess")).unwrap(),
        b"save1"
    );
    // 无临时目录残留
    assert!(fs::read_dir(&f.uk()).unwrap().all(|e| {
        let n = e.unwrap().file_name().to_string_lossy().into_owned();
        !n.starts_with(".saves-")
    }));

    // 拒绝路径穿越 / 非当前 profile 备份
    assert!(error_text(&svc.handle_command(AppCommand::RestoreSaveBackup("../x".into()))).contains("不合法"));
    let foreign = f.root.join("save_backups/Other-20260101-000000Z");
    fs::create_dir_all(&foreign).unwrap();
    assert!(error_text(&svc.handle_command(AppCommand::RestoreSaveBackup("Other-20260101-000000Z".into()))).contains("当前 profile"));
    assert!(error_text(&svc.handle_command(AppCommand::RestoreSaveBackup("UK-nope".into()))).contains("不存在"));

    // 无 saves 目录的备份报错
    fs::rename(f.uk().join("saves"), f.uk().join("saves-moved")).unwrap();
    assert!(error_text(&svc.handle_command(AppCommand::BackupSaves)).contains("没有 saves"));
    fs::rename(f.uk().join("saves-moved"), f.uk().join("saves")).unwrap();
}

#[test]
fn uninstall_mod_move_reject_and_rollback() {
    let f = Fixture::new();
    let mut svc = f.open();
    let disabled_id = mod_id(svc.state(), "DisabledMod");
    let events = svc.handle_command(AppCommand::UninstallMod(disabled_id));
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::TaskProgress(p) if p.kind == TaskProgressKind::Uninstall)));
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::TaskProgressDone)));
    let s = state_event(&events);
    assert!(!f.root.join("Mod/mods/DisabledMod").exists());
    assert!(!f.root.join("uninstalled").exists(), "不再创建 uninstalled 目录");
    assert!(s.mods.iter().all(|m| m.name != "DisabledMod"));
    assert!(!read_text(&f.uk().join("modlist.txt")).contains("DisabledMod"));
    assert!(f.uk().join("modlist.txt.autosave").exists());

    // 拒绝：Overwrite / 分组符 / 非托管 / 目录缺失
    assert!(error_text(&svc.handle_command(AppCommand::UninstallMod(-1))).contains("Overwrite"));
    let sep_id = s.mods.iter().find(|m| m.kind.is_separator()).unwrap().id;
    assert!(error_text(&svc.handle_command(AppCommand::UninstallMod(sep_id))).contains("分组符"));
    let unmanaged = s.mods.iter().find(|m| m.kind == ModKind::Unmanaged).unwrap().id;
    assert!(error_text(&svc.handle_command(AppCommand::UninstallMod(unmanaged))).contains("非托管"));
    let extra_id = mod_id(s, "ExtraMod");
    mossc_vfs::remove_tree_fast(&f.root.join("Mod/mods/ExtraMod")).unwrap();
    assert!(error_text(&svc.handle_command(AppCommand::UninstallMod(extra_id))).contains("目录不存在"));

    // modlist 写入失败时不删除模组目录
    write_file(&f.root.join("Mod/mods/ExtraMod/Extra.txt"), b"extra-again");
    let ml_path = f.uk().join("modlist.txt");
    let before_ml = fs::read(&ml_path).unwrap();
    let mut perms = fs::metadata(&ml_path).unwrap().permissions();
    perms.set_readonly(true);
    let _ = fs::set_permissions(&ml_path, perms);
    let _ = svc.handle_command(AppCommand::UninstallMod(extra_id));
    let events = wait_background(&mut svc);
    let mut perms = fs::metadata(&ml_path).unwrap().permissions();
    perms.set_readonly(false);
    let _ = fs::set_permissions(&ml_path, perms);
    if events.iter().any(|e| matches!(e, AppEvent::Error(_))) {
        assert!(f.root.join("Mod/mods/ExtraMod").is_dir(), "写盘失败不得删除目录");
        assert_eq!(fs::read(&ml_path).unwrap(), before_ml);
    }
}

#[test]
fn uninstall_mod_removes_its_plugins_from_profile_lists() {
    let f = Fixture::new();
    let mut svc = f.open();
    assert!(svc
        .state()
        .plugins
        .iter()
        .any(|p| p.name.eq_ignore_ascii_case("HighMod.esp")));
    let high = mod_id(svc.state(), "HighMod");
    let events = svc.handle_command(AppCommand::UninstallMod(high));
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::TaskProgress(_))));
    let events = wait_background(&mut svc);
    let s = state_event(&events);
    assert!(
        s.plugins
            .iter()
            .all(|p| !p.name.eq_ignore_ascii_case("HighMod.esp")),
        "已卸载模组的插件不应继续留在插件列表：{:?}",
        s.plugins.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    let ptxt = read_text(&f.uk().join("plugins.txt"));
    assert!(!ptxt.to_ascii_lowercase().contains("highmod.esp"), "{ptxt}");
    assert!(ptxt.contains('#'), "注释行应保留：{ptxt}");
    let loadorder = read_text(&f.uk().join("loadorder.txt"));
    assert!(
        !loadorder.to_ascii_lowercase().contains("highmod.esp"),
        "{loadorder}"
    );
    // 其它插件登记不受影响。
    assert!(ptxt.contains("DisabledPlugin.esp"), "{ptxt}");
}

#[test]
fn stray_document_saves_are_merged_into_profile_saves() {
    let f = Fixture::new();
    write_file(&f.uk().join("saves/Keep.ess"), b"keep");
    write_file(&f.uk().join("documents/Saves/Stray.ess"), b"stray");
    write_file(&f.uk().join("documents/Saves/Keep.ess"), b"older-copy");
    let svc = f.open();
    assert!(f.uk().join("saves/Stray.ess").is_file());
    assert_eq!(fs::read(f.uk().join("saves/Keep.ess")).unwrap(), b"keep");
    assert_eq!(fs::read(f.uk().join("saves/Stray.ess")).unwrap(), b"stray");
    assert!(!f.uk().join("documents/Saves").exists(), "遗留 Saves 目录应被移走");
    assert!(f.uk().join(".legacy-document-saves/Stray.ess").is_file());
    let names: Vec<&str> = svc.state().saves.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"Stray.ess"), "{names:?}");
}

#[test]
fn switch_profile_and_invalid() {
    let f = Fixture::new();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::SwitchProfile("Other".into()));
    let s = state_event(&events);
    assert_eq!(s.profile_name, "Other");
    assert_eq!(s.stats.total, 1);
    assert!(s.mods.iter().any(|m| m.name == "OtherMod"));
    assert!(s.saves.iter().any(|r| r.name == "existing.ess"));
    assert!(read_text(&f.root.join("settings.toml")).contains("profile = \"Other\""));
    // 切回
    let s = state_event(&svc.handle_command(AppCommand::SwitchProfile("UK".into()))).clone();
    assert_eq!(s.profile_name, "UK");
    assert!(s.mods.iter().any(|m| m.name == "HighMod"));
    // 不存在 / 不合法
    assert!(error_text(&svc.handle_command(AppCommand::SwitchProfile("NoSuch".into()))).contains("不存在"));
    assert!(error_text(&svc.handle_command(AppCommand::SwitchProfile("../UK".into()))).contains("不合法"));
    assert_eq!(svc.state().profile_name, "UK");
}

#[test]
fn switch_profile_same_returns_status() {
    let f = Fixture::new();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::SwitchProfile("UK".into()));
    assert!(matches!(events.first(), Some(AppEvent::Status(_))));
    assert_eq!(svc.state().profile_name, "UK");
}

#[test]
fn profile_manager_create_copy_rename_remove_update_and_switch() {
    let f = Fixture::new();
    let mut svc = f.open();
    let snap = profile_event(&svc.handle_command(AppCommand::LoadProfileManager)).clone();
    assert_eq!(snap.current, "UK");
    assert!(snap.profiles.iter().any(|p| p.name == "UK" && p.is_current));
    assert!(snap.profiles.iter().any(|p| p.name == "Other" && !p.is_current));

    // 创建：默认三个开关全开，列表文件存在，不成为当前档案
    let events = svc.handle_command(AppCommand::CreateProfile { name: "NewOne".into() });
    let snap = profile_event(&events).clone();
    assert!(snap.profiles.iter().any(|p| p.name == "NewOne" && !p.is_current));
    assert!(f.root.join("profiles/NewOne/modlist.txt").is_file());
    assert!(f.root.join("profiles/NewOne/plugins.txt").is_file());
    assert!(f.root.join("profiles/NewOne/saves").is_dir());
    let ini = read_text(&f.root.join("profiles/NewOne/settings.ini"));
    assert!(ini.contains("LocalSaves=true"), "{ini}");
    assert!(ini.contains("LocalSettings=true"), "{ini}");
    assert!(ini.contains("AutomaticArchiveInvalidation=true"), "{ini}");
    assert!(error_text(&svc.handle_command(AppCommand::CreateProfile { name: "NewOne".into() })).contains("已存在"));
    assert!(error_text(&svc.handle_command(AppCommand::CreateProfile { name: "../Escape".into() })).contains("不合法"));

    // 复制 UK：复制 settings 与 modlist 内容
    let events = svc.handle_command(AppCommand::CopyProfile { source: "UK".into(), name: "CopyUK".into() });
    assert!(profile_event(&events).profiles.iter().any(|p| p.name == "CopyUK"));
    let copied = read_text(&f.root.join("profiles/CopyUK/modlist.txt"));
    assert_eq!(copied, read_text(&f.uk().join("modlist.txt")));
    assert!(f.root.join("profiles/CopyUK/settings.ini").is_file());

    // 更新三个开关（非当前档案）
    let events = svc.handle_command(AppCommand::UpdateProfileSettings {
        profile: "Other".into(),
        local_saves: false,
        local_settings: true,
        automatic_archive_invalidation: true,
    });
    let snap = profile_event(&events);
    let other = snap.profiles.iter().find(|p| p.name == "Other").unwrap();
    assert!(!other.local_saves && other.local_settings && other.automatic_archive_invalidation);
    let ini = read_text(&f.root.join("profiles/Other/settings.ini"));
    assert!(ini.contains("LocalSaves=false"), "{ini}");
    assert!(ini.contains("AutomaticArchiveInvalidation=true"), "{ini}");

    // 不能移除当前档案
    assert!(error_text(&svc.handle_command(AppCommand::RemoveProfile("UK".into()))).contains("正在使用"));
    assert!(svc.handle_command(AppCommand::RemoveProfile("CopyUK".into())).iter().any(|e| matches!(e, AppEvent::Status(_))));
    assert!(!f.root.join("profiles/CopyUK").exists());

    // 重命名当前档案：目录、settings.toml 与运行状态同步更新
    let events = svc.handle_command(AppCommand::RenameProfile { old: "UK".into(), new: "Main".into() });
    assert_eq!(state_event(&events).profile_name, "Main");
    assert!(!f.root.join("profiles/UK").exists());
    assert!(f.root.join("profiles/Main/modlist.txt").is_file());
    assert!(read_text(&f.root.join("settings.toml")).contains("profile = \"Main\""));
    assert!(profile_event(&events).profiles.iter().any(|p| p.name == "Main" && p.is_current));

    // 切换到更新过开关的 Other，再切回 Main
    let events = svc.handle_command(AppCommand::SwitchProfile("Other".into()));
    assert_eq!(state_event(&events).profile_name, "Other");
    let events = svc.handle_command(AppCommand::SwitchProfile("Main".into()));
    assert_eq!(state_event(&events).profile_name, "Main");
    // 当前档案开关写盘后，状态仍可正常重载
    let events = svc.handle_command(AppCommand::UpdateProfileSettings {
        profile: "Main".into(),
        local_saves: false,
        local_settings: false,
        automatic_archive_invalidation: false,
    });
    assert_eq!(state_event(&events).profile_name, "Main");
    let ini = read_text(&f.root.join("profiles/Main/settings.ini"));
    assert!(ini.contains("LocalSaves=false"), "{ini}");
    assert!(ini.contains("LocalSettings=false"), "{ini}");
    assert!(ini.contains("AutomaticArchiveInvalidation=false"), "{ini}");
}

#[test]
fn legacy_instance_ini_is_migrated_to_mossc_ini() {
    let f = Fixture::new();
    let new_path = f.root.join("instance/SkyrimSE/MOSSC.ini");
    let old_path = f.root.join("instance/SkyrimSE/ModOrganizer.ini");
    fs::rename(&new_path, &old_path).unwrap();
    let settings_path = f.root.join("settings.toml");
    let settings = read_text(&settings_path);
    fs::write(
        &settings_path,
        settings.replace("MOSSC.ini", "ModOrganizer.ini"),
    )
    .unwrap();

    let mut svc = f.open();
    assert!(!old_path.exists(), "旧版实例配置应已无损更名");
    assert!(new_path.is_file(), "应生成 MOSSC.ini");
    let events = svc.handle_command(AppCommand::LoadInstanceManager);
    let snap = instance_event(&events).clone();
    assert!(snap
        .instances
        .iter()
        .any(|i| i.is_current && i.ini_path.ends_with("MOSSC.ini")));
}

#[test]
fn instance_manager_create_rename_update_switch_delete_and_guards() {
    let f = Fixture::new();
    let mut svc = f.open();
    let snap = instance_event(&svc.handle_command(AppCommand::LoadInstanceManager)).clone();
    assert!(snap.instances.iter().any(|i| i.name == "SkyrimSE" && i.is_current));
    assert!(snap.instances.iter().all(|i| i.game_name == "Skyrim Special Edition"));

    // 创建：克隆当前实例的可执行程序配置到新目录，可绑定独立数据目录与游戏根目录，不自动切换
    let alt_data = f.root.join("AltPack");
    let events = svc.handle_command(AppCommand::CreateInstance {
        name: "Second".into(),
        data_dir: alt_data.to_string_lossy().to_string(),
        game_path: f.root.join("game").to_string_lossy().to_string(),
    });
    let snap = instance_event(&events).clone();
    let second = snap.instances.iter().find(|i| i.name == "Second").expect("应出现新实例");
    assert!(!second.is_current);
    assert_eq!(second.base_directory, normalize_windows_path_str(&alt_data.to_string_lossy()));
    assert_eq!(second.selected_profile, "Default");
    assert!(alt_data.join("profiles/Default/modlist.txt").is_file());
    assert!(alt_data.join("mods").is_dir());
    assert!(second.game_executable.ends_with("SkyrimSE.exe"));
    assert!(f.root.join("instance/Second/MOSSC.ini").is_file());
    assert!(error_text(&svc.handle_command(AppCommand::CreateInstance {
        name: "Second".into(),
        data_dir: alt_data.to_string_lossy().to_string(),
        game_path: f.root.join("game").to_string_lossy().to_string(),
    }))
    .contains("已存在"));

    // 重命名非当前实例
    let events = svc.handle_command(AppCommand::RenameInstance {
        ini_path: second.ini_path.clone(),
        new_name: "Third".into(),
    });
    let snap = instance_event(&events).clone();
    let third = snap.instances.iter().find(|i| i.name == "Third").expect("重命名后应出现 Third");
    assert!(!f.root.join("instance/Second").exists());
    assert!(f.root.join("instance/Third/MOSSC.ini").is_file());

    // 修改游戏位置（当前非当前实例写入新值）
    let new_game = f.root.join("game-alt");
    fs::create_dir_all(&new_game).unwrap();
    let events = svc.handle_command(AppCommand::UpdateInstanceGamePath {
        ini_path: third.ini_path.clone(),
        game_path: new_game.to_string_lossy().to_string(),
    });
    let snap = instance_event(&events).clone();
    let third = snap.instances.iter().find(|i| i.name == "Third").unwrap();
    let expect_game = normalize_windows_path_str(&new_game.to_string_lossy());
    assert_eq!(third.game_path, expect_game);
    let ini = read_text(&f.root.join("instance/Third/MOSSC.ini"));
    assert!(ini.contains(&expect_game), "{ini}");

    // 切换实例：更新 settings.toml、重载 state.instance_path，再切回
    let events = svc.handle_command(AppCommand::SwitchInstance(third.ini_path.clone()));
    let s = state_event(&events);
    assert!(same_normalized_path(&s.instance_path, &f.root.join("instance/Third/MOSSC.ini")));
    assert!(read_text(&f.root.join("settings.toml")).to_ascii_lowercase().contains("instance/third/mossc.ini"));
    let snap = instance_event(&events);
    assert!(snap.instances.iter().any(|i| i.name == "Third" && i.is_current));
    let skyrim = snap.instances.iter().find(|i| i.name == "SkyrimSE").unwrap().ini_path.clone();
    let events = svc.handle_command(AppCommand::SwitchInstance(skyrim));
    assert!(same_normalized_path(&state_event(&events).instance_path, &f.root.join("instance/SkyrimSE/MOSSC.ini")));

    // 当前实例禁止删除；非当前实例可删除
    let cur_ini = normalize_windows_path_str(&f.root.join("instance/SkyrimSE/MOSSC.ini").to_string_lossy());
    assert!(error_text(&svc.handle_command(AppCommand::DeleteInstance(cur_ini))).contains("当前正在使用"));
    let events = svc.handle_command(AppCommand::DeleteInstance(third.ini_path.clone()));
    assert!(!instance_event(&events).instances.iter().any(|i| i.name == "Third"));
    assert!(!f.root.join("instance/Third").exists());

    // 越权：数据根之外伪造的 MOSSC.ini 不允许管理
    let outside = f.root.join("outside/Evil/MOSSC.ini");
    write_file(&outside, b"[General]\ngameName=Testing\n");
    assert!(error_text(&svc.handle_command(AppCommand::DeleteInstance(
        outside.to_string_lossy().to_string()
    )))
    .contains("只能管理"));
    assert!(outside.is_file());
    let _ = cur_ini;
}

#[test]
fn running_gate_blocks_all_writes_and_allows_readonly() {
    let f = Fixture::new();
    let mut svc = f.open();
    let s0 = svc.state().clone();
    let low_id = mod_id(&s0, "LowMod");
    let high_id = mod_id(&s0, "HighMod");
    let sep_id = s0.mods.iter().find(|m| m.kind.is_separator()).unwrap().id;
    let disabled_id = mod_id(&s0, "DisabledMod");
    let high_plugin_row = s0.plugins.iter().position(|p| p.name == "HighMod.esp").unwrap();

    // 准备一份可用于还原测试的备份（运行前创建）
    let backup_dir = f.root.join("save_backups/UK-20260101-000000Z");
    fs::create_dir_all(&backup_dir).unwrap();
    fs::write(backup_dir.join("ManualSave.ess"), b"backup").unwrap();

    // 快照文件内容
    let snap = |p: &Path| fs::read(p).ok();
    let files = [
        f.uk().join("modlist.txt"),
        f.uk().join("plugins.txt"),
        f.uk().join("loadorder.txt"),
        f.uk().join("settings.ini"),
        f.root.join("settings.toml"),
        f.root.join("instance/SkyrimSE/MOSSC.ini"),
        f.root.join("Mod/mods/LowMod/meta.ini"),
    ];
    let before: Vec<Option<Vec<u8>>> = files.iter().map(|p| snap(p)).collect();

    svc.enter_running_phase(4242, "模拟程序".into());
    assert!(svc.is_running());
    assert_eq!(svc.state().phase, Phase::Running);
    assert!(svc.caches.conflict_catalog.is_none());
    assert!(svc.caches.plugin_view.is_none());
    assert!(svc.state().mods.len() == 7, "运行态保留已渲染表格");
    assert!(!svc.state().plugins.is_empty());

    let write_cmds = vec![
        AppCommand::SwitchProfile("Other".into()),
        AppCommand::Refresh,
        AppCommand::ToggleMod(disabled_id),
        AppCommand::MoveMod { from: low_id, to: high_id },
        AppCommand::ToggleSeparator(sep_id),
        AppCommand::CreateSeparator("x".into()),
        AppCommand::RenameSeparator { id: sep_id, name: "y".into() },
        AppCommand::RemoveSeparator(sep_id),
        AppCommand::CleanOverwrite,
        AppCommand::SaveMeta { id: low_id, version: "x".into(), notes: "y".into() },
        AppCommand::TogglePlugin("HighMod.esp".into()),
        AppCommand::MovePlugin { from: high_plugin_row, to: 0 },
        AppCommand::SelectExecutable(1),
        AppCommand::Run,
        AppCommand::LaunchConfirmed,
        AppCommand::SaveExecutable {
            index: 0,
            title: "SKSE".into(),
            binary: "C:/x/skse.exe".into(),
            arguments: "".into(),
            working_directory: "".into(),
            output_mod: None,
        },
        AppCommand::DeleteDownload("foo.zip".into()),
        AppCommand::BackupSaves,
        AppCommand::RestoreSaveBackup("UK-20260101-000000Z".into()),
        AppCommand::UninstallMod(disabled_id),
    ];
    for cmd in write_cmds {
        let events = svc.handle_command(cmd.clone());
        let err = error_text(&events);
        assert!(err.contains("运行") || err.contains("锁定"), "命令 {cmd:?} 应被 Running 拒绝：{err}");
        assert!(svc.is_running(), "命令 {cmd:?} 不应解除 Running");
    }
    // 写盘均未发生
    for (p, b) in files.iter().zip(before.iter()) {
        assert_eq!(&snap(p), b, "运行期间文件被修改：{}", p.display());
    }
    assert!(f.root.join("downloads/foo.zip").exists());
    assert!(f.root.join("Mod/mods/DisabledMod").is_dir());
    assert!(f.root.join("overwrite/test.txt").exists());
    assert_eq!(fs::read(f.uk().join("saves/ManualSave.ess")).unwrap(), b"save1");
    assert!(!f.uk().join("plugins.txt.autosave").exists());

    // 只读命令允许
    let events = svc.handle_command(AppCommand::LoadMeta(low_id));
    assert!(matches!(events[0], AppEvent::MetaEditor { .. }));
    let events = svc.handle_command(AppCommand::LoadExecutableEditor(0));
    assert!(matches!(events[0], AppEvent::ExecutableEditor(_)));
    let low_info_id = mod_id(svc.state(), "LowMod");
    let events = svc.handle_command(AppCommand::LoadModInfo(low_info_id));
    assert!(matches!(events[0], AppEvent::ModInfo(_)));
    let events = svc.handle_command(AppCommand::LoadSettings);
    assert!(matches!(events[0], AppEvent::Settings(_)));
    let events = svc.handle_command(AppCommand::RequestLaunchDiagnostics);
    let text = match &events[0] {
        AppEvent::LaunchDiagnostics(t) => t.clone(),
        other => panic!("{other:?}"),
    };
    assert!(text.contains("模拟程序（PID 4242）"), "{text}");
    // poll_background_events 无监视线程时为空
    assert!(svc.poll_background_events().is_empty());

    // LaunchFinished 解除锁定并恢复编辑
    let events = svc.handle_command(AppCommand::LaunchFinished(0));
    assert!(events.iter().any(|e| matches!(e, AppEvent::LaunchFinished { code: 0, message } if message.contains("正常"))));
    let s = state_event(&events);
    assert_eq!(s.phase, Phase::Editing);
    assert!(svc.caches.plugin_view.is_some(), "退出后应增量重建视图");
    assert!(svc.caches.conflict_catalog.is_some());
    assert!(!svc.caches.meta_cache.is_empty(), "退出后重建模组视图应重新填充 meta 缓存");

    // 解锁后写操作恢复
    let s = state_event(&svc.handle_command(AppCommand::ToggleMod(disabled_id))).clone();
    assert!(s.mods.iter().find(|m| m.name == "DisabledMod").unwrap().active);
    // 未运行时 LaunchFinished 报错
    assert!(error_text(&svc.handle_command(AppCommand::LaunchFinished(1))).contains("没有正在运行"));
    // 非零退出码中文解码
    svc.enter_running_phase(555, "模拟程序".into());
    let events = svc.handle_command(AppCommand::LaunchFinished(0xC000_0005));
    let msg = events
        .iter()
        .find_map(|e| match e {
            AppEvent::LaunchFinished { message, .. } => Some(message.clone()),
            _ => None,
        })
        .unwrap();
    assert!(msg.contains("0xC0000005") && msg.contains("访问冲突"), "{msg}");
}

#[test]
fn mod_info_is_read_only_and_reports_metadata_and_plugins() {
    let f = Fixture::new();
    write_file(
        &f.root.join("Mod/mods/LowMod/meta.ini"),
        b"[General]\nversion=2.0\nnotes=note line\nmodid=42\ncomments=author note\nurl=https://example.invalid/mod\ninstallationFile=LowMod.7z\ncategory=Gameplay\nnexusCategory=7\n",
    );
    let mut svc = f.open();
    let files = [
        f.uk().join("modlist.txt"),
        f.uk().join("loadorder.txt"),
        f.root.join("Mod/mods/LowMod/meta.ini"),
    ];
    let before: Vec<Vec<u8>> = files.iter().map(|p| fs::read(p).unwrap()).collect();

    let high_id = mod_id(svc.state(), "HighMod");
    let events = svc.handle_command(AppCommand::LoadModInfo(high_id));
    let info = match &events[0] {
        AppEvent::ModInfo(info) => info.clone(),
        other => panic!("应返回 ModInfo，实际 {other:?}"),
    };
    assert_eq!(info.name, "HighMod");
    assert_eq!(info.kind, ModKind::Enabled);
    assert!(info.active);
    assert!(info.priority > 0);
    assert!(info.path.as_deref().unwrap_or("").ends_with("Mod/mods/HighMod"));
    assert!(info.dir_exists && info.meta_ini_present);
    assert_eq!(info.version.as_deref(), Some("high1"));
    assert_eq!(info.notes.as_deref(), Some("high"));
    assert_eq!(info.plugin_names, vec!["HighMod.esp".to_owned()]);

    let low_id = mod_id(svc.state(), "LowMod");
    let events = svc.handle_command(AppCommand::LoadModInfo(low_id));
    let info = match &events[0] {
        AppEvent::ModInfo(info) => info.clone(),
        other => panic!("应返回 ModInfo，实际 {other:?}"),
    };
    assert_eq!(info.version.as_deref(), Some("2.0"));
    assert_eq!(info.notes.as_deref(), Some("note line"));
    assert_eq!(info.modid.as_deref(), Some("42"));
    assert_eq!(info.comments.as_deref(), Some("author note"));
    assert_eq!(info.url.as_deref(), Some("https://example.invalid/mod"));
    assert_eq!(info.installation_file.as_deref(), Some("LowMod.7z"));
    assert_eq!(info.category.as_deref(), Some("Gameplay"));
    assert_eq!(info.nexus_category.as_deref(), Some("7"));
    assert!(info.conflict_wins + info.conflict_loses > 0, "LowMod/HighMod 存在 Textures/A.dds 冲突");

    // Overwrite 虚拟行：返回输出层路径，不尝试读取 meta.ini
    let events = svc.handle_command(AppCommand::LoadModInfo(-1));
    let info = match &events[0] {
        AppEvent::ModInfo(info) => info.clone(),
        other => panic!("应返回 ModInfo，实际 {other:?}"),
    };
    assert_eq!(info.kind, ModKind::Overwrite);
    assert!(info.path.as_deref().unwrap_or("").ends_with("overwrite"));
    assert!(!info.meta_ini_present);

    // 无对应行号报错
    assert!(error_text(&svc.handle_command(AppCommand::LoadModInfo(9999))).contains("无效"));

    // 全程只读
    for (p, b) in files.iter().zip(before.iter()) {
        assert_eq!(&fs::read(p).unwrap(), b, "只读信息面板不得写盘：{}", p.display());
    }
}

#[test]
fn mod_toggle_links_esp_and_optional_esp_roundtrip() {
    let f = Fixture::new();
    let mods = f.root.join("Mod/mods");
    write_file(&mods.join("MultiEsp/A.esp"), &tes4(0));
    write_file(&mods.join("MultiEsp/B.esp"), &tes4(0));
    let mut ml = read_text(&f.uk().join("modlist.txt"));
    ml.push_str("-MultiEsp\n");
    fs::write(f.uk().join("modlist.txt"), ml).unwrap();
    let mut svc = f.open();

    // 初始禁用：ESP 不应出现在右侧列表；plugins.txt 中如残留也会被隐藏
    let multi_id = mod_id(svc.state(), "MultiEsp");
    assert!(svc.state().plugins.iter().all(|p| !p.name.eq_ignore_ascii_case("A.esp")));

    // 启用模组 → 右侧联动启用其全部非可选 ESP
    let events = svc.handle_command(AppCommand::ToggleMod(multi_id));
    let s = state_event(&events);
    let a = s.plugins.iter().find(|p| p.name.eq_ignore_ascii_case("A.esp")).expect("A.esp 应出现");
    let b = s.plugins.iter().find(|p| p.name.eq_ignore_ascii_case("B.esp")).expect("B.esp 应出现");
    assert!(a.active && b.active, "启用模组应联动启用 ESP");
    assert!(a.source_mod.as_deref() == Some("MultiEsp"));
    let ptx = read_text(&f.uk().join("plugins.txt"));
    assert!(ptx.contains("*A.esp") && ptx.contains("*B.esp"), "{ptx}");

    // 右键单独停用 ESP：不影响左侧模组
    let events = svc.handle_command(AppCommand::TogglePlugin("B.esp".into()));
    let s = state_event(&events);
    let m = s.mods.iter().find(|m| m.id == multi_id).unwrap();
    assert_eq!(m.kind, ModKind::Enabled, "停用 ESP 不应影响左侧模组");
    assert!(s.plugins.iter().find(|p| p.name.eq_ignore_ascii_case("B.esp")).is_some_and(|p| !p.active));

    // 把 B.esp 设为可选：写入 meta.ini，并从右侧隐藏；A.esp 仍启用
    let events = svc.handle_command(AppCommand::SetPluginOptional {
        mod_id: multi_id,
        plugin: "B.esp".into(),
        optional: true,
    });
    let s = state_event(&events);
    assert!(s.mods.iter().find(|m| m.id == multi_id).unwrap().active);
    assert!(s.plugins.iter().find(|p| p.name.eq_ignore_ascii_case("A.esp")).is_some_and(|p| p.active));
    assert!(s.plugins.iter().all(|p| !p.name.eq_ignore_ascii_case("B.esp")), "可选 ESP 应从右侧列表隐藏");
    let meta = read_text(&mods.join("MultiEsp/meta.ini"));
    assert!(meta.to_ascii_lowercase().contains("optionalesps"), "{meta}");
    // 事件末尾附带刷新后的 ModInfo
    let info = events.iter().rev().find_map(|e| match e {
        AppEvent::ModInfo(i) => Some(i.clone()),
        _ => None,
    }).expect("应返回刷新后的 ModInfo");
    assert_eq!(info.optional_esps, vec!["B.esp".to_owned()]);
    assert_eq!(info.available_esps, vec!["A.esp".to_owned()]);

    // 禁用模组 → ESP 从右侧消失；重新启用 → 只联动启用可用 ESP，可选 ESP 保持不显示
    svc.handle_command(AppCommand::ToggleMod(multi_id));
    let s = svc.state();
    assert!(s.plugins.iter().all(|p| !p.name.eq_ignore_ascii_case("A.esp")));
    assert!(s.plugins.iter().all(|p| !p.name.eq_ignore_ascii_case("B.esp")));
    svc.handle_command(AppCommand::ToggleMod(multi_id));
    let s = svc.state();
    assert!(s.plugins.iter().find(|p| p.name.eq_ignore_ascii_case("A.esp")).is_some_and(|p| p.active));
    assert!(s.plugins.iter().all(|p| !p.name.eq_ignore_ascii_case("B.esp")));

    // 移回可用 ESP → 写入 plugins.txt 并重新出现在右侧（启用）
    let events = svc.handle_command(AppCommand::SetPluginOptional {
        mod_id: multi_id,
        plugin: "B.esp".into(),
        optional: false,
    });
    let s = state_event(&events);
    assert!(s.plugins.iter().find(|p| p.name.eq_ignore_ascii_case("B.esp")).is_some_and(|p| p.active));
}

#[test]
fn bsa_pack_and_extract_into_overwrite() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 准备待压缩目录
    let src = f.root.join("Mod/bsa_src");
    write_file(&src.join("meshes/thing.nif"), b"nifdata");
    write_file(&src.join("textures/t.dds"), b"ddsdata");
    let src_str = normalize_windows_path_str(&src.to_string_lossy());
    let events = svc.handle_command(AppCommand::PackBsa(src_str));
    let bsa_path = f.root.join("overwrite/bsa_src.bsa");
    assert!(bsa_path.is_file(), "应写入 Overwrite/bsa_src.bsa：{events:?}");
    assert!(events.iter().any(|e| matches!(e, AppEvent::StateUpdated(_))));
    // Overwrite 根目录已有其他文件时，解压应进入 BSA 同名子文件夹，不覆盖已有内容。
    write_file(&f.root.join("overwrite/keep.txt"), b"keep");
    let events = svc.handle_command(AppCommand::ExtractBsa(
        normalize_windows_path_str(&bsa_path.to_string_lossy()),
    ));
    assert!(events.iter().any(|e| matches!(e, AppEvent::StateUpdated(_))), "{events:?}");
    assert_eq!(fs::read(f.root.join("overwrite/keep.txt")).unwrap(), b"keep");
    assert_eq!(
        fs::read(f.root.join("overwrite/bsa_src/meshes/thing.nif")).unwrap(),
        b"nifdata"
    );
    assert_eq!(
        fs::read(f.root.join("overwrite/bsa_src/textures/t.dds")).unwrap(),
        b"ddsdata"
    );
    assert!(!f.root.join("overwrite/meshes").exists());
    // 拒绝非 BSA 文件
    let err = error_text(&svc.handle_command(AppCommand::ExtractBsa(
        normalize_windows_path_str(&f.root.join("overwrite/test.txt").to_string_lossy()),
    )));
    assert!(err.contains(".bsa"), "{err}");
}

#[test]
fn saves_recursive_listing_and_detail_event() {
    let f = Fixture::new();
    write_file(&f.uk().join("saves/CharA/My Save.ess"), b"TESV_SAVEGAME");
    write_file(&f.uk().join("saves/CharA/My Save.skse"), b"co");
    let mut svc = f.open();
    let s = svc.state();
    let names: Vec<&str> = s.saves.iter().map(|r| r.name.as_str()).collect();
    assert!(names.contains(&"ManualSave.ess"));
    assert!(names.contains(&"CharA/My Save.ess"), "{names:?}");
    assert!(names.iter().all(|n| !n.ends_with(".skse")));
    let events = svc.handle_command(AppCommand::LoadSaveInfo("CharA/My Save.ess".into()));
    let info = events.iter().find_map(|e| match e {
        AppEvent::SaveInfo(i) => Some(i.clone()),
        _ => None,
    }).expect("应返回 SaveInfo");
    assert_eq!(info.name, "CharA/My Save.ess");
    assert_eq!(info.file_size, 13);
    assert!(info.error.is_some(), "非法最小存档应给出可展示错误而非崩溃");
    assert!(error_text(&svc.handle_command(AppCommand::LoadSaveInfo("../x.ess".into()))).contains("无效"));
}

#[test]
fn delete_save_removes_ess_and_skse_and_rejects_invalid_paths() {
    let f = Fixture::new();
    write_file(&f.uk().join("saves/CharA/Target.ess"), b"ess");
    write_file(&f.uk().join("saves/CharA/Target.skse"), b"skse");
    write_file(&f.uk().join("saves/CharA/Other.ess"), b"other");
    let mut svc = f.open();
    let ev = svc.handle_command(AppCommand::DeleteSave("CharA/Target.ess".into()));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(!f.uk().join("saves/CharA/Target.ess").exists());
    assert!(!f.uk().join("saves/CharA/Target.skse").exists());
    assert!(f.uk().join("saves/CharA/Other.ess").is_file());
    assert!(svc.state().saves.iter().all(|s| s.name != "CharA/Target.ess"));
    let err = error_text(&svc.handle_command(AppCommand::DeleteSave("../outside.ess".into())));
    assert!(err.contains("无效"), "{err}");
    let err = error_text(&svc.handle_command(AppCommand::DeleteSave("CharA/Other.skse".into())));
    assert!(err.contains(".ess"), "{err}");
    assert!(f.uk().join("saves/CharA/Other.ess").is_file());
}

#[test]
fn settings_snapshot_is_read_only() {
    let f = Fixture::new();
    let mut svc = f.open();
    let settings_path = LauncherSettings::path(&f.root);
    let before = fs::read(&settings_path).unwrap();
    let events = svc.handle_command(AppCommand::LoadSettings);
    let info = match &events[0] {
        AppEvent::Settings(s) => s.clone(),
        other => panic!("应返回 Settings，实际 {other:?}"),
    };
    assert!(!info.data_root.is_empty());
    assert!(info.settings_file.ends_with("settings.toml"));
    assert_eq!(info.profile_name, "UK");
    assert!(!info.selected_executable.is_empty());
    assert!(info.mods_dir.ends_with("mods"));
    assert!(info.overwrite_dir.ends_with("overwrite"));
    assert!(info.instance_path.ends_with("MOSSC.ini"));
    assert_eq!(fs::read(&settings_path).unwrap(), before, "只读设置快照不得改写 settings.toml");
}

#[test]
fn save_settings_validates_writes_and_reloads() {
    let f = Fixture::new();
    let mut svc = f.open();
    let before = fs::read(LauncherSettings::path(&f.root)).unwrap();
    let empty = svc.handle_command(AppCommand::SaveSettings {
        mods_dir: String::new(),
        overwrite_dir: "x".into(),
        instance_ini: "y".into(),
        theme: "light".into(),
        language: "zh-CN".into(),
        nexus_username: String::new(),
        nexus_api_key: String::new(),
        show_download_details: true,
        compact_download_list: false,
        collapse_separators_on_start: true,
        show_unmanaged_mods: true,
        show_dirty_plugin_flags: true,
    });
    assert!(error_text(&empty).contains("不能为空"));
    assert_eq!(fs::read(LauncherSettings::path(&f.root)).unwrap(), before);

    let new_mods = f.root.join("Mod/mods2");
    fs::create_dir_all(&new_mods).unwrap();
    let mods_str = new_mods.to_string_lossy().to_string();
    let old_over = normalize_windows_path_str(&svc.state().overwrite_dir.to_string_lossy());
    let old_ini = normalize_windows_path_str(&svc.state().instance_path.to_string_lossy());
    let events = svc.handle_command(AppCommand::SaveSettings {
        mods_dir: mods_str.clone(),
        overwrite_dir: old_over.clone(),
        instance_ini: old_ini.clone(),
        theme: "light".into(),
        language: "zh-CN".into(),
        nexus_username: String::new(),
        nexus_api_key: String::new(),
        show_download_details: true,
        compact_download_list: false,
        collapse_separators_on_start: true,
        show_unmanaged_mods: true,
        show_dirty_plugin_flags: true,
    });
    assert!(
        events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已保存"))),
        "events = {events:?}"
    );
    let saved = LauncherSettings::load(&f.root).unwrap();
    assert_eq!(saved.mods_dir, mods_str);
    assert_eq!(svc.state().mods_dir, new_mods);
    let events = svc.handle_command(AppCommand::LoadSettings);
    let info = match &events[0] {
        AppEvent::Settings(s) => s.clone(),
        other => panic!("应返回 Settings，实际 {other:?}"),
    };
    assert!(info.mods_dir.ends_with("mods2"));
}

fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let crc = crc32(data);
        let offset = out.len() as u32;
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x800u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn write_7z_fixture(path: &Path, entries: &[(&str, &[u8])]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let file = fs::File::create(path).unwrap();
    let mut writer = sevenz_turbo::ArchiveWriter::new(file).expect("创建 7z 夹具写入器");
    for (name, data) in entries {
        writer
            .push_archive_entry(sevenz_turbo::ArchiveEntry::new_file(name), Some(*data))
            .expect("写入 7z 夹具条目");
    }
    writer.finish().expect("完成 7z 夹具");
}

fn wait_background(svc: &mut AppService) -> Vec<AppEvent> {
    let mut all = Vec::new();
    for _ in 0..2000 {
        all.extend(svc.poll_background_events());
        if !all.is_empty() && svc.state().background_jobs == 0 {
            return all;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if !all.is_empty() {
        return all;
    }
    panic!("后台任务超时未完成");
}

fn wait_until(mut cond: impl FnMut() -> bool) {
    for _ in 0..500 {
        if cond() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("等待条件超时");
}












#[test]
fn theme_language_and_settings_preferences_roundtrip() {
    let f = Fixture::new();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::SetTheme("dark".into()));
    assert!(events.iter().any(|e| matches!(e, AppEvent::StateUpdated(s) if s.theme == "dark")));
    assert_eq!(LauncherSettings::load(&f.root).unwrap().theme, "dark");
    assert!(error_text(&svc.handle_command(AppCommand::SetTheme("neon".into()))).contains("不支持的主题"));

    // 语言改为跟随系统自动检测：内置语言选项统一归一化为 "auto"，实际界面语言由系统语言决定。
    let expected_builtin = if mossc_vfs::system_language_hint() == "zh-CN" {
        "zh-CN"
    } else {
        "en-US"
    };
    let events = svc.handle_command(AppCommand::SetLanguage("en-us".into()));
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::StateUpdated(s) if s.language == expected_builtin)));
    assert_eq!(LauncherSettings::load(&f.root).unwrap().language, "auto");
    assert!(error_text(&svc.handle_command(AppCommand::SetLanguage("fr-FR".into()))).contains("不支持的语言"));

    let mods_dir = normalize_windows_path_str(&svc.state().mods_dir.to_string_lossy());
    let overwrite_dir = normalize_windows_path_str(&svc.state().overwrite_dir.to_string_lossy());
    let instance_ini = normalize_windows_path_str(&svc.state().instance_path.to_string_lossy());
    let events = svc.handle_command(AppCommand::SaveSettings {
        mods_dir,
        overwrite_dir,
        instance_ini,
        theme: "light".into(),
        language: "zh-CN".into(),
        nexus_username: "  alice  ".into(),
        nexus_api_key: " api-key ".into(),
        show_download_details: false,
        compact_download_list: true,
        collapse_separators_on_start: false,
        show_unmanaged_mods: false,
        show_dirty_plugin_flags: false,
    });
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已保存"))));
    let saved = LauncherSettings::load(&f.root).unwrap();
    assert!(!saved.show_download_details);
    assert!(saved.compact_download_list);
    assert!(!saved.collapse_separators_on_start);
    assert!(!saved.show_unmanaged_mods);
    assert!(!saved.show_dirty_plugin_flags);
    assert!(!svc.state().show_download_details);
    assert!(svc.state().compact_download_list);
    assert!(!svc.state().collapse_separators_on_start);
    assert!(!svc.state().show_unmanaged_mods);
    assert!(!svc.state().show_dirty_plugin_flags);
    assert_eq!(saved.theme, "blue");
    assert_eq!(saved.language, "auto");
    assert_eq!(saved.nexus_username, "alice");
    assert_eq!(saved.nexus_api_key, "api-key");
    assert_eq!(svc.state().theme, "blue");
    assert_eq!(svc.state().language, expected_builtin);
    assert_eq!(svc.state().nexus_username, "alice");
    assert!(svc.state().nexus_api_key_configured);
}

#[test]
fn virtual_data_and_archive_layers_follow_enabled_order() {
    let f = Fixture::new();
    write_file(&f.root.join("game/Data/Skyrim.esm.bsa"), b"base-bsa");
    write_file(&f.root.join("Mod/mods/HighMod/HighMod.bsa"), b"mod-bsa");
    write_file(&f.root.join("Mod/mods/HighMod/Textures/A.dds"), b"high-again");
    let svc = f.open();
    let s = svc.state();

    let tex = s
        .data_tree
        .find("textures/a.dds")
        .expect("虚拟 Data 树应包含贴图路径");
    assert_eq!(tex.source, "HighMod");
    assert!(tex.conflict);
    assert_eq!(tex.providers, 2);
    let textures_dir = s.data_tree.find("textures").expect("应存在 textures 目录节点");
    assert!(textures_dir.is_dir);
    assert_eq!(textures_dir.file_count, 1);
    assert_eq!(textures_dir.conflict_count, 1);

    let game_file = s
        .data_tree
        .find("DataFile.txt")
        .expect("虚拟 Data 树应包含游戏本体文件");
    assert_eq!(game_file.source, "游戏本体");
    assert!(!game_file.conflict);

    let ow = s
        .data_tree
        .find("test.txt")
        .expect("虚拟 Data 树应包含 Overwrite 输出");
    assert_eq!(ow.source, "Overwrite");

    let archive_paths: Vec<&str> = s.archives.iter().map(|a| a.path.as_str()).collect();
    assert!(archive_paths.iter().any(|p| p.eq_ignore_ascii_case("Skyrim.esm.bsa")));
    assert!(archive_paths.iter().any(|p| p.eq_ignore_ascii_case("HighMod.bsa")));
    let high_bsa = s
        .archives
        .iter()
        .find(|a| a.path.eq_ignore_ascii_case("HighMod.bsa"))
        .unwrap();
    assert_eq!(high_bsa.source, "HighMod");
    assert_eq!(high_bsa.format, "BSA");
    assert_eq!(high_bsa.size, 7);
}

#[test]
fn format_size_is_readable() {
    assert_eq!(format_size(0), "0 B");
    assert_eq!(format_size(1023), "1023 B");
    assert_eq!(format_size(1024), "1.0 KB");
    assert_eq!(format_size(1536), "1.5 KB");
    assert_eq!(format_size(1024 * 1024), "1.0 MB");
    assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.00 GB");
}

#[test]
fn unique_destination_appends_suffix() {
    let f = Fixture::new();
    let dl = f.root.join("downloads");
    assert_eq!(unique_destination(&dl, "foo.zip", false), dl.join("foo-2.zip"));
    assert_eq!(unique_destination(&dl, "bar", true), dl.join("bar-2"));
    assert_eq!(unique_destination(&dl, "fresh.bin", false), dl.join("fresh.bin"));
    write_file(&dl.join("dup.txt"), b"1");
    write_file(&dl.join("dup-2.txt"), b"2");
    assert_eq!(unique_destination(&dl, "dup.txt", false), dl.join("dup-3.txt"));
    write_file(&dl.join("nodot"), b"1");
    assert_eq!(unique_destination(&dl, "nodot", false), dl.join("nodot-2"));
}

#[test]
fn top_level_name_validation_rejects_traversal() {
    assert!(validate_top_level_name("foo.zip").is_ok());
    assert!(validate_top_level_name("存档 一").is_ok());
    for bad in ["", " foo", "foo ", ".", "..", "../evil", "a/b", "a\\b", "C:evil", "a\0b"] {
        assert!(validate_top_level_name(bad).is_err(), "应拒绝：{bad:?}");
    }
}


#[test]
fn rename_backup_move_overwrite_and_separator_group_toggle() {
    let f = Fixture::new();
    let mut svc = f.open();
    let low_id = mod_id(svc.state(), "LowMod");
    let _ = svc.handle_command(AppCommand::RenameMod {
        id: low_id,
        name: "LowModRenamed".into(),
    });
    assert!(f.root.join("Mod/mods/LowModRenamed/textures/a.dds").is_file());
    assert!(!f.root.join("Mod/mods/LowMod").exists());
    assert!(svc.state().mods.iter().any(|m| m.name == "LowModRenamed"));
    assert!(fs::read_to_string(f.uk().join("modlist.txt")).unwrap().contains("+LowModRenamed"));

    // 创建备份
    let high_id = mod_id(svc.state(), "HighMod");
    let events = svc.handle_command(AppCommand::BackupMod(high_id));
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已创建模组备份"))));
    let backups: Vec<PathBuf> = fs::read_dir(f.root.join("mod_backups/UK"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].join("HighMod.esp").is_file());
    assert!(backups[0].file_name().unwrap().to_string_lossy().ends_with("-HighMod"));

    // 移动 Overwrite 数据到模组
    let events = svc.handle_command(AppCommand::MoveOverwriteData {
        entries: vec!["test.txt".into()],
        target_mod: "ExtraMod".into(),
    });
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已将 Overwrite 中的 1 项数据移动到模组"))));
    assert!(f.root.join("Mod/mods/ExtraMod/test.txt").is_file());
    assert!(!f.root.join("overwrite/test.txt").exists());
    assert!(f.root.join("Mod/mods/ExtraMod/Extra.txt").is_file());

    // 分组符组全部关闭 / 全部启用（仅影响该组）
    let sep = svc
        .state()
        .mods
        .iter()
        .find(|m| m.kind.is_separator())
        .map(|m| m.id)
        .expect("应存在分组符");
    let _ = svc.handle_command(AppCommand::SetSeparatorModsEnabled { id: sep, enabled: false });
    {
        let s = svc.state();
        for n in ["HighMod", "LowModRenamed", "DisabledMod"] {
            assert!(!s.mods.iter().find(|m| m.name == n).unwrap().active, "{n} 应被关闭");
        }
        assert!(!s.mods.iter().find(|m| m.name == "ExtraMod").unwrap().active);
    }
    let _ = svc.handle_command(AppCommand::SetSeparatorModsEnabled { id: sep, enabled: true });
    {
        let s = svc.state();
        for n in ["HighMod", "LowModRenamed", "DisabledMod"] {
            assert!(s.mods.iter().find(|m| m.name == n).unwrap().active, "{n} 应被启用");
        }
        assert!(!s.mods.iter().find(|m| m.name == "ExtraMod").unwrap().active, "组外模组不受影响");
    }
}

#[test]
fn expanded_separator_moves_alone_and_collapsed_separator_moves_group() {
    // 展开分组符：只移动分组符这一行，组内模组留在原位置。
    let f = Fixture::new();
    let mut svc = f.open();
    let sep = svc
        .state()
        .mods
        .iter()
        .find(|m| m.kind.is_separator())
        .map(|m| m.id)
        .expect("应有分组符");
    let extra = mod_id(svc.state(), "ExtraMod");
    let events = svc.handle_command(AppCommand::MoveMod { from: sep, to: extra });
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let names: Vec<String> = svc
        .state()
        .mods
        .iter()
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(
        names,
        vec![
            "DLC: Dawnguard.esm",
            "分组_separator",
            "ExtraMod",
            "DisabledMod",
            "LowMod",
            "HighMod",
            "Overwrite"
        ]
    );

    // 折叠分组符：整组携带组内模组一起移动，组内相对顺序保持不变。
    let f2 = Fixture::new();
    let mut svc2 = f2.open();
    let sep2 = svc2
        .state()
        .mods
        .iter()
        .find(|m| m.kind.is_separator())
        .map(|m| m.id)
        .expect("应有分组符");
    let _ = svc2.handle_command(AppCommand::ToggleSeparator(sep2));
    let extra2 = mod_id(svc2.state(), "ExtraMod");
    let events = svc2.handle_command(AppCommand::MoveMod {
        from: sep2,
        to: extra2,
    });
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let names: Vec<String> = svc2
        .state()
        .mods
        .iter()
        .map(|m| m.name.clone())
        .collect();
    assert_eq!(
        names,
        vec![
            "DLC: Dawnguard.esm",
            "分组_separator",
            "DisabledMod",
            "LowMod",
            "HighMod",
            "ExtraMod",
            "Overwrite"
        ],
        "折叠分组应携带组内模组整块移动"
    );
}


#[test]
fn virtual_data_tree_hides_plugins_and_archives() {
    let f = Fixture::new();
    write_file(&f.root.join("game/Data/GameArchive.bsa"), b"base-bsa");
    write_file(&f.root.join("Mod/mods/HighMod/HighMod.bsa"), b"mod-bsa");
    let svc = f.open();
    let s = svc.state();
    assert!(s.data_tree.find("HighMod.bsa").is_none(), "封装包不应出现在数据树");
    assert!(s.data_tree.find("GameArchive.bsa").is_none(), "游戏本体封装包不应出现在数据树");
    assert!(s.data_tree.find("HighMod.esp").is_none(), "插件不应出现在数据树");
    assert!(s.data_tree.find("Skyrim.esm").is_none(), "本体主文件不应出现在数据树");
    assert!(s.data_tree.find("textures/a.dds").is_some());
    assert!(s.archives.iter().any(|a| a.path.eq_ignore_ascii_case("HighMod.bsa")));
    assert!(s.plugins.iter().any(|p| p.name == "HighMod.esp"));
}

#[test]
fn external_theme_language_and_tool_plugin_are_scanned_selectable_and_persisted() {
    let f = Fixture::new();
    write_file(
        &f.root.join("themes/ocean-night.toml"),
        b"format = 1\nid = \"ocean-night\"\nname = \"\xe6\xb7\xb1\xe6\xb5\xb7\xe5\xa4\x9c\xe8\x89\xb2\"\nbase = \"dark\"\n[colors]\nPANE = \"#0B1220\"\nACCENT_COLOR = \"#4FA3E3\"\n",
    );
    write_file(
        &f.root.join("languages/ja-custom.toml"),
        b"format = 1\nid = \"ja-custom\"\nname = \"\xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e\"\nbase = \"zh-CN\"\n[strings]\n\"\xe8\xae\xbe\xe7\xbd\xae\" = \"\xe8\xa8\xad\xe5\xae\x9a\"\n",
    );
    write_file(
        &f.root.join("plugins/py-tool/plugin.toml"),
        b"format = 1\nid = \"py-tool\"\nname = \"Python Tool\"\nversion = \"1.0.0\"\nruntime = \"python\"\nentry = \"main.py\"\n",
    );
    write_file(&f.root.join("plugins/py-tool/main.py"), b"print('hi')\n");
    let mut svc = f.open();
    assert_eq!(svc.state().themes.len(), 1);
    assert_eq!(svc.state().themes[0].id, "ocean-night");
    assert_eq!(svc.state().languages.len(), 1);
    assert_eq!(svc.state().tool_plugins.len(), 1);
    assert_eq!(svc.state().tool_plugins[0].id, "py-tool");

    // 设置面板数据应带出已安装主题/语言包，供下拉框追加条目。
    let settings_events = svc.handle_command(AppCommand::LoadSettings);
    let data = settings_events
        .iter()
        .find_map(|e| match e {
            AppEvent::Settings(d) => Some(d.clone()),
            _ => None,
        })
        .expect("应有 Settings 事件");
    assert_eq!(data.themes.len(), 1);
    assert_eq!(data.languages.len(), 1);

    let ev = svc.handle_command(AppCommand::SetTheme("ocean-night".into()));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(svc.state().theme, "ocean-night");
    assert!(svc.settings().theme == "ocean-night");
    let ev = svc.handle_command(AppCommand::SetLanguage("ja-custom".into()));
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(svc.state().language, "ja-custom");
    let saved = read_text(&f.root.join("settings.toml"));
    assert!(saved.contains("theme = \"ocean-night\""), "{saved}");
    assert!(saved.contains("language = \"ja-custom\""), "{saved}");

    // 重新打开服务仍能识别外部主题/语言，不因 id 非内置而回退。
    let reopened = f.open();
    assert_eq!(reopened.state().theme, "ocean-night");
    assert_eq!(reopened.state().language, "ja-custom");
    assert_eq!(reopened.state().themes.len(), 1);
}

fn error_text_opt(events: &[AppEvent]) -> Option<String> {
    events.iter().find_map(|e| match e {
        AppEvent::Error(m) => Some(m.clone()),
        _ => None,
    })
}


#[test]
fn explorer_picker_lists_dirs_files_places_and_rejects_missing_dir() {
    let f = Fixture::new();
    let picker = explore_directory_with_places(
        &f.root.join("downloads"),
        PickerPurpose::InstallMod,
        &f.root,
    )
    .unwrap();
    assert!(picker.entries.iter().any(|e| e.name == "bar" && e.is_dir), "{:?}", picker.entries);
    assert!(!picker.entries.iter().any(|e| e.name == "bar.zip"), "bar 目录条目不应重复");
    assert!(picker.current.ends_with("downloads"));
    assert!(picker.parent.is_some());
    assert!(picker.places.iter().any(|p| p.name == "下载"), "{:?}", picker.places);
    assert!(explore_directory_with_places(
        &f.root.join("not-exist"),
        PickerPurpose::InstallMod,
        &f.root
    )
    .is_err());
    assert!(default_install_browse_dir(&f.root).is_dir());
    // 实例数据目录 / 游戏根目录浏览：返回专用 PickerPurpose 并从当前实例对应目录起步。
    let mut svc = AppService::open(f.root.clone()).unwrap();
    let ev = svc.handle_command(AppCommand::BrowseInstanceFolder {
        kind: InstanceFolderKind::DataDir,
        path: None,
    });
    assert!(matches!(
        ev.first(),
        Some(AppEvent::ExplorerPicker(p)) if p.purpose == PickerPurpose::InstanceDataDir
    ));
    assert!(matches!(
        ev.first(),
        Some(AppEvent::ExplorerPicker(p)) if same_normalized_path(Path::new(&p.current), &f.root)
    ));
    let ev = svc.handle_command(AppCommand::BrowseInstanceFolder {
        kind: InstanceFolderKind::GameDir,
        path: None,
    });
    assert!(matches!(
        ev.first(),
        Some(AppEvent::ExplorerPicker(p)) if p.purpose == PickerPurpose::InstanceGameDir
    ));
    assert!(matches!(
        ev.first(),
        Some(AppEvent::ExplorerPicker(p)) if same_normalized_path(Path::new(&p.current), &f.root.join("game"))
    ));
}

#[test]
fn deferred_open_returns_fast_shell_then_background_scan_fills_conflicts_and_virtual_data() {
    let f = Fixture::new();
    let mut svc = AppService::open_deferred(f.root.clone()).unwrap();
    // 首屏立即可用：模组与插件已经就绪，重型索引标记为后台构建中。
    assert!(!svc.state().mods.is_empty());
    assert!(!svc.state().plugins.is_empty());
    assert_eq!(svc.state().background_jobs, 1);
    assert!(svc.state().initial_scan_pending);
    assert!(svc.state().conflict_summary.contains("后台"));
    assert_eq!(svc.state().data_tree.total_files, 0);

    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("后台索引完成"))));
    assert!(!svc.state().initial_scan_pending);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, AppEvent::StateUpdated(_)))
            .count(),
        1,
        "初始后台扫描完成只应推送一次完整 StateUpdated"
    );
    assert_eq!(svc.state().background_jobs, 0);
    assert!(!svc.state().conflict_summary.contains("后台"));
    assert!(svc.state().conflict_files > 0, "{}", svc.state().conflict_summary);
    assert!(svc.state().data_tree.total_files > 0);
    assert!(svc.state().data_tree.find("textures/a.dds").is_some());

    // 后台完成后的最终状态与同步打开一致（模组/插件/冲突/数据树）。
    let sync = AppService::open(f.root.clone()).unwrap();
    let a = svc.state();
    let b = sync.state();
    assert_eq!(a.conflict_files, b.conflict_files);
    assert_eq!(a.conflict_unique_files, b.conflict_unique_files);
    assert_eq!(a.data_tree.total_files, b.data_tree.total_files);
    assert_eq!(a.plugins.len(), b.plugins.len());
    assert_eq!(a.mods.len(), b.mods.len());

    // GUI 延迟模式下切换模组：状态立即更新，虚拟 Data 树在后台重建完成后增量刷新。
    let disabled_id = mod_id(svc.state(), "DisabledMod");
    let events = svc.handle_command(AppCommand::ToggleMod(disabled_id));
    assert!(state_event(&events).mods.iter().find(|m| m.name == "DisabledMod").unwrap().active);
    assert_eq!(svc.state().background_jobs, 1);
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::StateUpdated(_))));
    assert_eq!(svc.state().background_jobs, 0);
    assert!(svc.state().data_tree.find("Disabled.txt").is_some());
}

#[test]
fn deferred_scan_completes_without_scanning_download_archives() {
    let f = Fixture::new();
    write_file(
        &f.root.join("downloads/Pack.zip"),
        &make_zip(&[("Data/Textures/a.dds", b"a")]),
    );
    // 7z 包只存在于 downloads/ 顶层；后台索引与状态重建都不应尝试读取封装包摘要。
    write_file(&f.root.join("downloads/Bundle.7z"), b"not-a-real-7z");
    let mut svc = AppService::open_deferred(f.root.clone()).unwrap();
    let events = wait_background(&mut svc);
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("后台索引完成"))));
    assert!(!svc.scan.pending);
    let names: Vec<&str> = svc.state().downloads.iter().map(|d| d.name.as_str()).collect();
    assert!(names.contains(&"Pack.zip"), "{names:?}");
    assert!(names.contains(&"Bundle.7z"), "{names:?}");
}

#[test]
fn vfs_session_is_lazy_and_commands_do_not_create_worker() {
    let f = Fixture::new();
    let mut svc = AppService::open_deferred(f.root.clone()).unwrap();
    let _ = wait_background(&mut svc);
    // 原生 Parallel 流程：启动/浏览/普通命令阶段不创建 VFS 工作线程，也不在后台清空重建会话。
    let disabled_id = mod_id(svc.state(), "DisabledMod");
    let _ = svc.handle_command(AppCommand::ToggleMod(disabled_id));
    let _ = wait_background(&mut svc);
    assert!(svc.vfs.worker.is_none());
    assert!(svc.vfs.applied_mappings.is_none());
    svc.shutdown();
}

#[test]
fn launch_diagnostics_reports_mapping_timing_and_session_state() {
    let f = Fixture::new();
    let mut svc = AppService::open(f.root.clone()).unwrap();
    svc.vfs.mapping_ms = Some(10497.0);
    svc.vfs.mapping_error = Some("模拟失败".into());
    let events = svc.handle_command(AppCommand::RequestLaunchDiagnostics);
    let text = events
        .iter()
        .find_map(|e| match e {
            AppEvent::LaunchDiagnostics(t) => Some(t.clone()),
            _ => None,
        })
        .expect("应返回启动诊断文本");
    assert!(text.contains("启动优化"), "text={text}");
    assert!(text.contains("10497 ms"), "text={text}");
    assert!(text.contains("模拟失败"), "text={text}");
    assert!(text.contains("映射会话状态"), "text={text}");
}

#[test]
fn launch_diagnostics_reports_recent_launch_timing_and_preparing_lock_rules() {
    let f = Fixture::new();
    let mut svc = AppService::open(f.root.clone()).unwrap();
    svc.last_launch_timing = Some(LaunchTiming {
        total_ms: 1280.0,
        plan_ms: 12.0,
        mapping_ms: 1200.0,
        compat_ms: 40.0,
        spawn_ms: 28.0,
        mapping_reused: true,
    });
    let events = svc.handle_command(AppCommand::RequestLaunchDiagnostics);
    let text = events
        .iter()
        .find_map(|e| match e {
            AppEvent::LaunchDiagnostics(t) => Some(t.clone()),
            _ => None,
        })
        .expect("应返回启动诊断文本");
    assert!(text.contains("最近一次启动：总耗时 1280 ms"), "text={text}");
    assert!(text.contains("映射准备 1200 ms"), "text={text}");
    assert!(text.contains("进程创建 28 ms"), "text={text}");
    assert!(text.contains("复用已有基础映射会话"), "text={text}");

    assert!(super::helpers::preparing_block_message(&AppCommand::RequestLaunchDiagnostics).is_none());
    assert!(
        super::helpers::preparing_block_message(&AppCommand::Run)
            .is_some_and(|m| m.contains("同一时间只允许启动一个程序"))
    );
    assert!(
        super::helpers::preparing_block_message(&AppCommand::ToggleMod(1))
            .is_some_and(|m| m.contains("暂时锁定"))
    );
}


#[test]
fn safe_mode_locks_writes_and_fatal_classification_works() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 无运行中进程时进入安全模式：不挂起任何进程，但立即锁定写命令并发出 SafeMode 事件。
    let events = svc.handle_command(AppCommand::EnterSafeMode {
        reason: "测试重大故障".into(),
    });
    assert!(events
        .iter()
        .any(|e| matches!(e, AppEvent::SafeMode { reason } if reason == "测试重大故障")));
    assert!(svc.state().safe_mode);
    assert_eq!(svc.state().safe_mode_reason, "测试重大故障");
    assert!(svc.safe.suspended_pids.is_empty());
    // 安全模式期间写命令一律被拒绝，只读诊断/退出命令放行。
    let blocked_events = svc.handle_command(AppCommand::SetTheme("dark".into()));
    let blocked = error_text(&blocked_events);
    assert!(blocked.contains("安全模式"), "{blocked}");
    assert_eq!(svc.state().theme, "blue");
    let exit_events = svc.handle_command(AppCommand::ExitSafeMode);
    assert!(exit_events
        .iter()
        .any(|e| matches!(e, AppEvent::Status(m) if m.contains("已退出安全模式"))));
    assert!(!svc.state().safe_mode);
    assert!(svc.state().safe_mode_reason.is_empty());

    // 重大错误文案与致命退出码判定。
    assert!(is_critical_failure_message("USVFS 映射失败：无法挂钩子进程"));
    assert!(is_critical_failure_message("内部错误：线程 panic"));
    assert!(is_critical_failure_message("fatal access violation 0xC0000005"));
    assert!(!is_critical_failure_message("找不到模组目录"));
    assert!(is_fatal_exit_code(0xC0000005));
    assert!(is_fatal_exit_code(0xC0000409));
    assert!(!is_fatal_exit_code(0));
    assert!(!is_fatal_exit_code(1));
    // 列举允许命令。
    assert!(safe_mode_allows(&AppCommand::ExitSafeMode));
    assert!(safe_mode_allows(&AppCommand::RequestLaunchDiagnostics));
    assert!(safe_mode_allows(&AppCommand::LoadAgentChoices));
    assert!(!safe_mode_allows(&AppCommand::Refresh));
    assert!(!safe_mode_allows(&AppCommand::ConnectAgent { id: "x".into() }));
}

#[test]
fn version_column_compares_local_version_with_nexus_newest_version() {
    let f = Fixture::new();
    // HighMod：本地 2.0 与 N 网 2.0.0 语义相同 → 已最新；LowMod：1.0 < 1.5 → 落后。
    write_file(
        &f.root.join("Mod/mods/HighMod/meta.ini"),
        b"[General]\nversion=2.0\nnewestVersion=2.0.0\nnotes=high\n",
    );
    write_file(
        &f.root.join("Mod/mods/LowMod/meta.ini"),
        b"[General]\nversion=1.0\nnewestVersion=1.5\nnotes=low\n",
    );
    let svc = f.open();
    let s = svc.state();
    let high = s.mods.iter().find(|m| m.name == "HighMod").unwrap();
    assert_eq!(high.version_status, ModVersionStatus::UpToDate);
    assert_eq!(high.newest_version.as_deref(), Some("2.0.0"));
    let low = s.mods.iter().find(|m| m.name == "LowMod").unwrap();
    assert_eq!(low.version_status, ModVersionStatus::Outdated);
    let disabled = s.mods.iter().find(|m| m.name == "DisabledMod").unwrap();
    assert_eq!(disabled.version_status, ModVersionStatus::Unknown);
    assert!(versions_match("v1.2.0", "1.2"));
    assert!(!versions_match("1.2.1", "1.2"));
    assert!(mod_version_is_outdated("1.9", "1.10"));
    assert!(!mod_version_is_outdated("1.10", "1.9"));
    assert!(!mod_version_is_outdated("2.0", "2.0.0"));
}







#[test]
fn baseline_fixture_has_no_dependency_or_order_problems() {
    let f = Fixture::new();
    let svc = f.open();
    let s = svc.state();
    // 本机 LOOT masterlist 可能把官方 master 标为脏插件（随环境变化），
    // 因此这里只断言基线不存在依赖、缺失与排序问题。
    assert!(
        s.health
            .groups
            .iter()
            .all(|g| g.category == crate::model::CheckCategory::DirtyPlugin),
        "基线夹具不应有依赖/缺失/排序问题：{:?}",
        s.health
    );
}

#[test]
fn health_report_surfaces_disabled_prereq_missing_master_and_order_anomaly() {
    let f = Fixture::new();
    let mods = f.root.join("Mod/mods");
    // 已停用模组 DisabledPack 提供 OnlyInDisabledPack.esm。
    write_file(&mods.join("DisabledPack/OnlyInDisabledPack.esm"), &tes4(1));
    // 启用模组 EnabledPack 的插件依赖：停用模组里的前置、完全不存在的 Master、以及 HighMod.esp。
    write_file(
        &mods.join("EnabledPack/EnabledPack.esp"),
        &tes4_with_masters(
            0,
            &["OnlyInDisabledPack.esm", "Nowhere.esm", "HighMod.esp"],
        ),
    );
    // EnabledPack 放在 HighMod 下面（更高优先级/更晚加载）就会自动排到 HighMod 之后；
    // 这里直接改 loadorder.txt，让 EnabledPack.esp 排在 HighMod.esp 之前以触发排序异常。
    write_file(
        &f.uk().join("modlist.txt"),
        b"# modlist\n+HighMod\n+EnabledPack\n+LowMod\n-DisabledMod\n-DisabledPack\n-\xe5\x88\x86\xe7\xbb\x84_separator\n-ExtraMod\n",
    );
    write_file(
        &f.uk().join("plugins.txt"),
        b"# plugins\n*HighMod.esp\n*EnabledPack.esp\n",
    );
    write_file(
        &f.uk().join("loadorder.txt"),
        b"# loadorder\nSkyrim.esm\nUpdate.esm\nDawnguard.esm\nHearthFires.esm\nDragonborn.esm\nEnabledPack.esp\nHighMod.esp\n",
    );

    let svc = f.open();
    let s = svc.state();
    let categories: Vec<crate::model::CheckCategory> = s
        .health
        .groups
        .iter()
        .map(|g| g.category)
        .filter(|c| *c != crate::model::CheckCategory::DirtyPlugin)
        .collect();
    assert_eq!(
        categories,
        vec![
            crate::model::CheckCategory::MissingPrerequisite,
            crate::model::CheckCategory::MissingMaster,
            crate::model::CheckCategory::LoadOrder,
        ],
        "{:?}",
        s.health
    );
    let non_dirty_issues = s
        .health
        .issues()
        .filter(|i| i.category != crate::model::CheckCategory::DirtyPlugin)
        .count();
    assert_eq!(non_dirty_issues, 3, "{:?}", s.health);
    let issues: Vec<(String, String)> = s
        .health
        .issues()
        .map(|i| (i.title.clone(), i.detail.clone()))
        .collect();
    assert!(
        issues
            .iter()
            .any(|(t, d)| t.contains("前置模组未启用：DisabledPack")
                && d.contains("OnlyInDisabledPack.esm")
                && d.contains("EnabledPack.esp")),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|(t, d)| t == "缺失 Master：Nowhere.esm" && d.contains("EnabledPack.esp")),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|(t, _)| t.contains("排序异常：EnabledPack.esp") && t.contains("HighMod.esp")),
        "{issues:?}"
    );
    // Refresh 后检查结果保持一致。
    let mut svc = svc;
    let ev = svc.handle_command(AppCommand::Refresh);
    let s = state_event(&ev);
    let after = s
        .health
        .issues()
        .filter(|i| i.category != crate::model::CheckCategory::DirtyPlugin)
        .count();
    assert_eq!(after, 3, "{:?}", s.health);
}

#[test]
fn export_diagnostics_writes_zip_without_credentials() {
    let f = Fixture::new();
    let mut svc = f.open();
    // 打开服务之后再在 settings.toml 追加敏感标记，模拟真实凭据；导出包不得包含它。
    let sentinel = "MOSSC_SECRET_SENTINEL_9f3a";
    let settings_path = f.root.join("settings.toml");
    let mut settings_text = read_text(&settings_path);
    settings_text.push_str(&format!("\napi_key = \"{sentinel}\"\n"));
    write_file(&settings_path, settings_text.as_bytes());
    write_file(&f.root.join("agent-credentials.json"), sentinel.as_bytes());
    // 日志：一份普通日志与一个子目录（子目录应被跳过）。
    write_file(&f.root.join("logs/run.log"), b"MOSSC run log line\n");
    write_file(&f.root.join("logs/nested/ignored.log"), b"should not appear\n");

    let ev = svc.handle_command(AppCommand::ExportDiagnostics);
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let (path_text, entries, bytes) = ev
        .iter()
        .find_map(|e| match e {
            AppEvent::DiagnosticsExported { path, entries, bytes } => {
                Some((path.clone(), *entries, *bytes))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("缺少 DiagnosticsExported 事件：{ev:?}"));
    let path = PathBuf::from(&path_text);
    assert!(path.is_file(), "诊断包不存在：{path_text}");
    assert_eq!(path.parent(), Some(f.root.join("diagnostics").as_path()));
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        name.starts_with("MOSSC-diagnostics-") && name.ends_with(".zip"),
        "{name}"
    );
    let data = fs::read(&path).unwrap();
    assert_eq!(data.len() as u64, bytes);
    assert!(data.starts_with(b"PK\x03\x04"), "不是 ZIP 文件");
    let text = String::from_utf8_lossy(&data);
    for expected in [
        "summary.txt",
        "environment.txt",
        "instance.txt",
        "checks.txt",
        "profile/modlist.txt",
        "profile/plugins.txt",
        "profile/loadorder.txt",
        "logs/run.log",
    ] {
        assert!(text.contains(expected), "诊断包缺少条目：{expected}");
    }
    assert!(entries >= 8, "条目数应至少 8：{entries}");
    assert!(text.contains("MOSSC run log line"));
    assert!(!text.contains("nested/ignored.log"), "不应包含日志子目录");
    assert!(!text.contains(sentinel), "诊断包泄漏了 settings 凭据标记");
    assert!(
        ev.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("诊断包已导出"))),
        "{ev:?}"
    );
    // 再次导出应生成不重名的新文件。
    let ev2 = svc.handle_command(AppCommand::ExportDiagnostics);
    let path2 = ev2
        .iter()
        .find_map(|e| match e {
            AppEvent::DiagnosticsExported { path, .. } => Some(path.clone()),
            _ => None,
        })
        .unwrap();
    assert_ne!(path_text, path2, "连续两次导出不应互相覆盖");
}

#[test]
fn export_modlist_is_shareable_and_omits_local_paths_and_credentials() {
    let f = Fixture::new();
    write_file(
        &f.root.join("Mod/mods/HighMod/meta.ini"),
        b"[General]\nversion=high1\nmodid=12345\nnotes=high\n",
    );
    let mut svc = f.open();
    let sentinel = "MOSSC_SECRET_SENTINEL_MODLIST_7b2e";
    let settings_path = f.root.join("settings.toml");
    let mut settings_text = read_text(&settings_path);
    settings_text.push_str(&format!("\napi_key = \"{sentinel}\"\n"));
    write_file(&settings_path, settings_text.as_bytes());

    let events = svc.handle_command(AppCommand::ExportModList);
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let (path_text, mods, plugins, bytes) = events
        .iter()
        .find_map(|e| match e {
            AppEvent::ModListExported {
                path,
                mods,
                plugins,
                bytes,
            } => Some((path.clone(), *mods, *plugins, *bytes)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("缺少 ModListExported 事件：{events:?}"));
    let path = PathBuf::from(&path_text);
    assert!(path.is_file(), "模组清单不存在：{path_text}");
    assert_eq!(path.parent(), Some(f.root.join("diagnostics").as_path()));
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        name.starts_with("MOSSC-modlist-") && name.ends_with(".txt"),
        "{name}"
    );
    let text = read_text(&path);
    assert_eq!(text.len() as u64, bytes);
    assert!(mods >= 2, "应导出启用的普通模组：{text}");
    assert!(plugins >= 1, "应导出插件顺序：{text}");
    for expected in [
        "MOSSC 模组清单",
        "配置档案：UK",
        "HighMod | 优先级",
        "版本 high1",
        "N 网 ID 12345",
        "HighMod.esp | 启用",
        "LowMod",
    ] {
        assert!(text.contains(expected), "缺少“{expected}”：{text}");
    }
    assert!(!text.contains("DisabledMod"), "未启用模组不应导出：{text}");
    let root_text = f.root.to_string_lossy().to_string();
    assert!(!text.contains(&root_text), "清单不应包含本机路径：{text}");
    assert!(!text.contains(sentinel), "清单不应包含 settings.toml 凭据：{text}");
    // 连续导出不应互相覆盖。
    let ev2 = svc.handle_command(AppCommand::ExportModList);
    let path2 = ev2
        .iter()
        .find_map(|e| match e {
            AppEvent::ModListExported { path, .. } => Some(path.clone()),
            _ => None,
        })
        .unwrap();
    assert_ne!(path_text, path2);
}

#[test]
fn import_mo2_instance_writes_new_instance_and_leaves_source_untouched() {
    let f = Fixture::new();
    let mut svc = f.open();
    let fake_docs = f.root.join("CDocuments");
    let fake_local = f.root.join("CLocalAppData");
    svc.documents_dir = fake_docs.clone();
    svc.local_appdata_dir = fake_local.clone();
    let mo2 = f.root.join("MO2 Port");
    write_file(&mo2.join("mods/SkyUI/skyui.txt"), b"a");
    write_file(&mo2.join("mods/Pack/pack.txt"), b"b");
    write_file(&mo2.join("overwrite/ow.txt"), b"ow");
    write_file(&mo2.join("profiles/MyList/modlist.txt"), b"+SkyUI\n-Pack\n");
    write_file(&mo2.join("profiles/MyList/plugins.txt"), b"*SkyUI.esp\n");
    write_file(
        &mo2.join("profiles/MyList/loadorder.txt"),
        b"Skyrim.esm\nSkyUI.esp\n",
    );
    let game_fwd = normalize_windows_path_str(&f.root.join("game").to_string_lossy());
    let mo2_ini = format!(
        "[General]\r\ngameName=Skyrim Special Edition\r\nselected_profile=@ByteArray(MyList)\r\ngamePath=@ByteArray({})\r\n\r\n[customExecutables]\r\nsize=1\r\n1\\title=MO2 SKSE\r\n1\\binary={}/skse64_loader.exe\r\n1\\arguments=-forcesteamloader\r\n1\\workingDirectory={}\r\n",
        game_fwd.replace('/', "\\\\"),
        game_fwd,
        game_fwd
    );
    write_file(&mo2.join("ModOrganizer.ini"), mo2_ini.as_bytes());
    let snapshot = |dir: &Path| -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(cur) = stack.pop() {
            let mut entries: Vec<_> = fs::read_dir(&cur).unwrap().flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push((p.clone(), fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    };
    let before = snapshot(&mo2);

    let c_drive = fake_docs
        .join("My Games")
        .join("Skyrim Special Edition");
    write_file(&c_drive.join("Skyrim.ini"), b"[General]\nSIni=1\n");
    write_file(&c_drive.join("SkyrimPrefs.ini"), b"[Display]\nSize=1\n");
    write_file(&c_drive.join("Saves/save1.ess"), b"save-bytes");
    write_file(&c_drive.join("SKSE/skse.log"), b"skse-log");
    let local_game = fake_local.join("Skyrim Special Edition");
    write_file(&local_game.join("SKSE/skse64.log"), b"local-log");
    let ev = svc.handle_command(AppCommand::ImportMo2Instance {
        source: mo2.to_string_lossy().to_string(),
        thorough: false,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(
        ev.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已导入 MO2 实例“MO2-MO2 Port”") && m.contains("2 个模组") && m.contains("MyList") && m.contains("已复制") && m.contains("原 MO2 数据与 C 盘游戏文件未改动"))),
        "{ev:?}"
    );
    let manager = instance_event(&ev);
    assert!(
        manager.instances.iter().any(|i| i.name == "MO2-MO2 Port"),
        "{:?}",
        manager.instances
    );
    assert!(
        manager.instances.iter().any(|i| i.name == "SkyrimSE"),
        "原有实例应保留：{:?}",
        manager.instances
    );

    let ini_path = f.root.join("instance/MO2-MO2 Port/MOSSC.ini");
    let copied_root = f.root.clone();
    let bytes = fs::read(&ini_path).expect("应写入新实例 MOSSC.ini");
    let parsed = mossc_core::instance::InstanceFile::parse(&bytes).unwrap();
    let cfg = parsed.config();
    assert_eq!(cfg.selected_profile.as_deref(), Some("MyList"));
    let copied_fwd = normalize_windows_path_str(&copied_root.to_string_lossy());
    assert_eq!(cfg.base_directory.as_deref(), Some(copied_fwd.as_str()));
    assert!(
        f.root
            .join("instance/MO2-MO2 Port/game-config/Skyrim.ini")
            .is_file()
    );
    // 数据复制到数据根同级目录，实例配置与 game-config 同在 instance/<实例名>/。
    assert_eq!(fs::read(copied_root.join("mods/SkyUI/skyui.txt")).unwrap(), b"a");
    assert_eq!(fs::read(copied_root.join("mods/Pack/pack.txt")).unwrap(), b"b");
    assert_eq!(
        fs::read(copied_root.join("profiles/MyList/modlist.txt")).unwrap(),
        b"+SkyUI\n-Pack\n"
    );
    assert!(copied_root.join("profiles/MyList/settings.ini").is_file());
    assert!(copied_root.join("downloads").is_dir());
    assert!(copied_root.join("cache").is_dir());
    assert!(copied_root.join("overwrite").is_dir());
    assert!(copied_root.join("tool").is_dir());
    // C 盘游戏实例配置复制到实例 game-config，存档/文档/本地数据复制到当前档案；源目录不改动。
    assert_eq!(
        fs::read(f.root.join("instance/MO2-MO2 Port/game-config/Skyrim.ini")).unwrap(),
        b"[General]\nSIni=1\n"
    );
    assert_eq!(fs::read(copied_root.join("profiles/MyList/saves/save1.ess")).unwrap(), b"save-bytes");
    assert_eq!(fs::read(copied_root.join("profiles/MyList/documents/SKSE/skse.log")).unwrap(), b"skse-log");
    assert_eq!(fs::read(copied_root.join("profiles/MyList/localdata/SKSE/skse64.log")).unwrap(), b"local-log");
    assert!(!copied_root.join("profiles/MyList/Skyrim.ini").exists());
    assert!(!f.root.join("instances").exists());
    assert_eq!(fs::read(c_drive.join("Skyrim.ini")).unwrap(), b"[General]\nSIni=1\n");
    assert_eq!(fs::read(local_game.join("SKSE/skse64.log")).unwrap(), b"local-log");
    assert_eq!(cfg.game_path.as_deref(), Some(game_fwd.as_str()));
    assert_eq!(cfg.game_name.as_deref(), Some("Skyrim Special Edition"));
    assert!(
        cfg.executables.iter().any(|e| e.title == "MO2 SKSE" && e.arguments == "-forcesteamloader"),
        "{:?}",
        cfg.executables
    );
    // 原 MO2 目录逐文件字节不变（不复制、不改动）。
    assert_eq!(before, snapshot(&mo2), "导入不得改动原 MO2 目录");
    // 当前激活实例不变（导入后由用户手动切换）。
    assert_eq!(svc.state().profile_name, "UK");

    // 再次导入同一目录得到重名递增的新实例。
    let ev2 = svc.handle_command(AppCommand::ImportMo2Instance {
        source: mo2.join("mods").to_string_lossy().to_string(),
        thorough: false,
    });
    assert!(error_text_opt(&ev2).is_none(), "{ev2:?}");
    assert!(
        f.root.join("instance/MO2-MO2 Port-2/MOSSC.ini").is_file(),
        "选择 mods 子目录应上溯到 MO2 根目录并生成 -2 实例"
    );

    // 选择非 MO2 目录给出明确错误。
    let bad = f.root.join("game");
    let ev3 = svc.handle_command(AppCommand::ImportMo2Instance {
        source: bad.to_string_lossy().to_string(),
        thorough: false,
    });
    let msg = error_text_opt(&ev3).unwrap_or_default();
    assert!(msg.contains("不是 MO2 根目录"), "{ev3:?}");
}

#[test]
fn batch_mods_operations_enable_move_uninstall() {
    let f = Fixture::new();
    let mut svc = f.open();
    let s = svc.state().clone();
    let high = mod_id(&s, "HighMod");
    let low = mod_id(&s, "LowMod");
    let disabled = mod_id(&s, "DisabledMod");
    let sep = s.mods.iter().find(|m| m.kind.is_separator()).unwrap().id;

    // 批量启用：已启用的 LowMod 保持不变，DisabledMod 启用，混入分组符被跳过。
    let events = svc.handle_command(AppCommand::SetModsEnabled {
        ids: vec![disabled, low, sep],
        enabled: true,
    });
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let s = state_event(&events).clone();
    assert_eq!(
        s.mods.iter().find(|m| m.name == "DisabledMod").unwrap().kind,
        ModKind::Enabled
    );
    assert_eq!(
        s.mods.iter().find(|m| m.name == "LowMod").unwrap().kind,
        ModKind::Enabled
    );
    let ml = read_text(&f.uk().join("modlist.txt"));
    assert!(ml.contains("+DisabledMod"), "{ml}");

    // 批量停用 HighMod 与 DisabledMod。
    let s_now = svc.state().clone();
    let high_now = mod_id(&s_now, "HighMod");
    let disabled_now = mod_id(&s_now, "DisabledMod");
    let events = svc.handle_command(AppCommand::SetModsEnabled {
        ids: vec![high_now, disabled_now],
        enabled: false,
    });
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let ml = read_text(&f.uk().join("modlist.txt"));
    assert!(ml.contains("-HighMod") && ml.contains("-DisabledMod"), "{ml}");

    // 批量移入分组：HighMod 和 ExtraMod 移到分组符紧邻上方（列表中紧邻分组符下方）。
    let s_now = svc.state().clone();
    let high_now = mod_id(&s_now, "HighMod");
    let extra_now = mod_id(&s_now, "ExtraMod");
    let sep_now = s_now.mods.iter().find(|m| m.kind.is_separator()).unwrap().id;
    let events = svc.handle_command(AppCommand::MoveModsToGroup {
        ids: vec![high_now, extra_now],
        separator_id: sep_now,
    });
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let s = state_event(&events).clone();
    let sep_pos = s.mods.iter().position(|m| m.kind.is_separator()).unwrap();
    let group: Vec<&str> = s.mods[sep_pos + 1..]
        .iter()
        .take_while(|m| !m.kind.is_separator() && m.kind != ModKind::Overwrite)
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(
        group,
        vec!["DisabledMod", "ExtraMod", "HighMod", "LowMod"],
        "移入分组的模组应按名称正常排序，不能倒序：{:?}",
        s.mods.iter().map(|m| m.name.clone()).collect::<Vec<_>>()
    );
    let ml = read_text(&f.uk().join("modlist.txt"));
    let sep_pos = ml.lines().position(|l| l.contains("_separator")).unwrap();
    assert!(
        ml.lines().nth(sep_pos - 1).unwrap_or("").contains("DisabledMod"),
        "分组按名称排序后文件顺序应反向对应界面显示：\n{ml}"
    );
    assert_eq!(
        ml.lines()
            .filter(|l| l.contains("HighMod") || l.contains("ExtraMod"))
            .count(),
        2,
        "移动后不得复制条目：\n{ml}"
    );

    // 批量检查更新：没有 N 网 modid 的模组给出明确提示而非崩溃。
    let s_now = svc.state().clone();
    let ids_now = vec![mod_id(&s_now, "HighMod"), mod_id(&s_now, "ExtraMod")];
    let events = svc.handle_command(AppCommand::CheckModsUpdates(ids_now));
    assert!(error_text_opt(&events).is_some(), "{events:?}");

    // 批量卸载：两个模组目录移入回收站（测试构建直接删除），modlist 移除对应行。
    let s_now = svc.state().clone();
    let low_now = mod_id(&s_now, "LowMod");
    let disabled_now = mod_id(&s_now, "DisabledMod");
    let sep_now = s_now.mods.iter().find(|m| m.kind.is_separator()).unwrap().id;
    let events = svc.handle_command(AppCommand::UninstallMods(vec![low_now, disabled_now, sep_now]));
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let events = wait_background(&mut svc);
    assert!(error_text_opt(&events).is_none(), "{events:?}");
    let s = state_event(&events).clone();
    let _ = (high, low, disabled, sep);
    assert!(
        s.mods.iter().all(|m| m.name != "LowMod" && m.name != "DisabledMod"),
        "names={:?} ml={} kind={:?}",
        s.mods.iter().map(|m| (m.name.clone(), m.kind)).collect::<Vec<_>>(),
        read_text(&f.uk().join("modlist.txt")),
        s.mods.iter().find(|m| m.name == "LowMod" || m.name == "DisabledMod").map(|m| m.kind)
    );
    assert!(!f.root.join("Mod/mods/LowMod").exists());
    assert!(!f.root.join("Mod/mods/DisabledMod").exists());
    assert!(!f.root.join("uninstalled").exists());
    let ml = read_text(&f.uk().join("modlist.txt"));
    assert!(!ml.contains("LowMod") && !ml.contains("DisabledMod"), "{ml}");
}


#[test]
fn game_ini_editor_roundtrip_preserves_unknown_sections_encoding_and_rejects_invalid() {
    let f = Fixture::new();
    let mut svc = f.open();
    let game_config = f.root.join("instance/SkyrimSE/game-config");
    let skyrim_ini = game_config.join("Skyrim.ini");
    // UTF-8 BOM + CRLF + 注释 + 未识别节/键：保存后必须逐字节保留。
    let mut original: Vec<u8> = vec![0xEF, 0xBB, 0xBF];
    original.extend_from_slice(
        b"; top comment\r\n[General]\r\nbUseHardwareAcceleration=1\r\n[UnknownSection]\r\nSomeCustomKey = keep me\r\n; tail comment\r\n",
    );
    write_file(&skyrim_ini, &original);

    let ev = svc.handle_command(AppCommand::LoadGameIni {
        file: crate::model::GameIniFile::Skyrim,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let data = ev
        .iter()
        .find_map(|e| match e {
            AppEvent::GameIniEditor(d) => Some(d.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("缺少 GameIniEditor 事件：{ev:?}"));
    assert!(data.exists);
    assert_eq!(data.instance, "SkyrimSE");
    assert_eq!(data.file, crate::model::GameIniFile::Skyrim);
    assert!(
        data.path.ends_with("instance/SkyrimSE/game-config/Skyrim.ini"),
        "{}",
        data.path
    );
    assert!(data.content.contains("[UnknownSection]"));
    assert!(data.content.contains("SomeCustomKey = keep me"));

    // 未修改内容直接保存：编码、BOM、行尾与未识别节/键保持原样。
    let ev = svc.handle_command(AppCommand::SaveGameIni {
        file: crate::model::GameIniFile::Skyrim,
        content: data.content.clone(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(
        ev.iter()
            .any(|e| matches!(e, AppEvent::Status(m) if m.contains("已保存实例游戏配置 Skyrim.ini"))),
        "{ev:?}"
    );
    assert_eq!(fs::read(&skyrim_ini).unwrap(), original);

    // 修改其中一行后保存：其他内容与 CRLF/BOM 仍保留。
    let edited = data
        .content
        .replace("bUseHardwareAcceleration=1", "bUseHardwareAcceleration=0");
    let ev = svc.handle_command(AppCommand::SaveGameIni {
        file: crate::model::GameIniFile::Skyrim,
        content: edited,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let saved = fs::read(&skyrim_ini).unwrap();
    assert!(saved.starts_with(&[0xEF, 0xBB, 0xBF]));
    let text = String::from_utf8(saved[3..].to_vec()).unwrap();
    assert!(text.contains("[UnknownSection]\r\nSomeCustomKey = keep me\r\n"));
    assert!(text.contains("bUseHardwareAcceleration=0\r\n"));
    assert!(!text.contains("\n\n"), "{text:?}");
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            assert!(i > 0 && text.as_bytes()[i - 1] == b'\r', "出现非 CRLF 行尾：{text:?}");
        }
    }

    // SkyrimPrefs.ini 尚不存在：读取返回空内容，保存后创建；SkyrimCustom.ini 同样可编辑。
    let prefs_path = game_config.join("SkyrimPrefs.ini");
    let _ = fs::remove_file(&prefs_path);
    let ev = svc.handle_command(AppCommand::LoadGameIni {
        file: crate::model::GameIniFile::SkyrimPrefs,
    });
    let prefs = ev
        .iter()
        .find_map(|e| match e {
            AppEvent::GameIniEditor(d) => Some(d.clone()),
            _ => None,
        })
        .unwrap();
    assert!(!prefs.exists);
    assert!(prefs.content.is_empty());
    let ev = svc.handle_command(AppCommand::SaveGameIni {
        file: crate::model::GameIniFile::SkyrimPrefs,
        content: "[Display]\niSize W=1920\n".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(
        fs::read(&prefs_path).unwrap(),
        b"[Display]\r\niSize W=1920\r\n"
    );
    let ev = svc.handle_command(AppCommand::SaveGameIni {
        file: crate::model::GameIniFile::SkyrimCustom,
        content: "[General]\nCustom=1\n".into(),
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(
        fs::read(game_config.join("SkyrimCustom.ini")).unwrap(),
        b"[General]\r\nCustom=1\r\n"
    );

    // 非法内容被拒绝。
    let ev = svc.handle_command(AppCommand::SaveGameIni {
        file: crate::model::GameIniFile::Skyrim,
        content: "bad\0value".into(),
    });
    assert!(
        error_text_opt(&ev).unwrap_or_default().contains("非法空字符"),
        "{ev:?}"
    );
}

#[test]
fn instance_game_config_migrates_profile_inis_and_cleans_duplicates() {
    let f = Fixture::new();
    let uk_ini = f.root.join("profiles/UK/Skyrim.ini");
    write_file(&uk_ini, b"[General]\nFromProfile=1\n");
    let other_ini = f.root.join("profiles/Other/Skyrim.ini");
    write_file(&other_ini, b"[General]\nOther=1\n");
    let _svc = f.open();
    let target = f.root.join("instance/SkyrimSE/game-config/Skyrim.ini");
    assert_eq!(fs::read(&target).unwrap(), b"[General]\nFromProfile=1\n");
    assert!(!uk_ini.exists(), "迁移后应清理档案级 INI");
    assert!(!other_ini.exists());
    assert!(
        f.root
            .join("cache/legacy-profile-ini/Other/Skyrim.ini")
            .is_file(),
        "不同档案的不同内容应备份"
    );
    assert!(f
        .root
        .join("instance/SkyrimSE/game-config/SkyrimPrefs.ini")
        .is_file());
    assert!(f
        .root
        .join("instance/SkyrimSE/game-config/SkyrimCustom.ini")
        .is_file());
}

#[test]
fn warning_ignore_roundtrip_and_visible_count() {
    let f = Fixture::new();
    // 构造真实健康检查问题（缺失 Master），验证忽略后角标可见计数下降并持久化。
    let mods = f.root.join("Mod/mods");
    write_file(
        &mods.join("EnabledPack/EnabledPack.esp"),
        &tes4_with_masters(0, &["Nowhere.esm"]),
    );
    write_file(
        &f.uk().join("modlist.txt"),
        b"# modlist\n+HighMod\n+EnabledPack\n+LowMod\n-DisabledMod\n-\xe5\x88\x86\xe7\xbb\x84_separator\n-ExtraMod\n",
    );
    write_file(&f.uk().join("plugins.txt"), b"# plugins\n*HighMod.esp\n*EnabledPack.esp\n");
    write_file(
        &f.uk().join("loadorder.txt"),
        b"# loadorder\nSkyrim.esm\nUpdate.esm\nDawnguard.esm\nHearthFires.esm\nDragonborn.esm\nHighMod.esp\nEnabledPack.esp\n",
    );
    let mut svc = f.open();
    let before = svc.state().clone();
    let issue = before
        .health
        .issues()
        .next()
        .cloned()
        .expect("夹具应存在至少一条检查问题");
    let key = crate::health_warning_key(&issue);
    let visible_before = before.visible_warning_count();
    assert!(visible_before >= 1);
    let ev = svc.handle_command(AppCommand::SetWarningIgnored {
        key: key.clone(),
        ignored: true,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    let after = svc.state();
    assert!(after.warning_is_ignored(&key));
    assert_eq!(after.visible_warning_count(), visible_before - 1);
    let saved = fs::read_to_string(f.root.join("settings.toml")).unwrap();
    assert!(saved.contains("ignored_warnings"), "{saved}");
    // 重新打开服务后忽略状态仍然保留。
    let reopened = f.open();
    assert!(reopened.state().warning_is_ignored(&key));
    let mut svc = reopened;
    let ev = svc.handle_command(AppCommand::SetWarningIgnored {
        key,
        ignored: false,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert_eq!(svc.state().visible_warning_count(), visible_before);
}

#[test]
fn batch_move_mods_reorders_contiguously_before_target() {
    let f = Fixture::new();
    let mut svc = f.open();
    let s = svc.state().clone();
    let ordinary: Vec<_> = s
        .mods
        .iter()
        .filter(|m| m.kind.is_ordinary() && m.id >= 0)
        .cloned()
        .collect();
    assert!(ordinary.len() >= 3, "夹具应至少有 3 个普通模组");
    let moving: Vec<String> = ordinary.iter().take(2).map(|m| m.name.clone()).collect();
    let target = ordinary
        .iter()
        .find(|m| !moving.contains(&m.name))
        .unwrap()
        .clone();
    let ev = svc.handle_command(AppCommand::MoveMods {
        ids: ordinary.iter().take(2).map(|m| m.id).collect(),
        to: target.id,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(
        ev.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("移动到"))),
        "{ev:?}"
    );
    let after = svc.state().clone();
    let names: Vec<&str> = after.mods.iter().map(|m| m.name.as_str()).collect();
    let p0 = names.iter().position(|n| *n == moving[0]).unwrap();
    let p1 = names.iter().position(|n| *n == moving[1]).unwrap();
    let pt = names.iter().position(|n| n == &target.name).unwrap();
    assert_eq!((p0 as isize - p1 as isize).abs(), 1, "所选模组应相邻：{names:?}");
    let start = p0.min(p1);
    assert_eq!(start + 2, pt, "所选块应紧挨目标行上方：{names:?}");
    // 目标本身在所选集合内时不动。
    let s = svc.state().clone();
    let a = s.mods.iter().find(|m| m.kind.is_ordinary()).unwrap().clone();
    let ev = svc.handle_command(AppCommand::MoveMods { ids: vec![a.id], to: a.id });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
}

#[test]
fn import_mo2_thorough_copies_and_deletes_original_sources() {
    let f = Fixture::new();
    let mut svc = f.open();
    let base = std::env::temp_dir().join(format!(
        "mossc-thorough-import-{}",
        std::process::id()
    ));
    let _ = mossc_vfs::remove_tree_fast(&base);
    let mo2 = base.join("MO2 Thorough");
    write_file(&mo2.join("mods/ThoroughMod/file.txt"), b"t");
    write_file(&mo2.join("profiles/ThoroughProfile/modlist.txt"), b"+ThoroughMod\n");
    write_file(&mo2.join("profiles/ThoroughProfile/plugins.txt"), b"");
    write_file(&mo2.join("profiles/ThoroughProfile/loadorder.txt"), b"");
    let game_fwd = normalize_windows_path_str(&f.root.join("game").to_string_lossy());
    let mo2_ini = format!(
        "[General]\r\ngameName=Skyrim Special Edition\r\nselected_profile=@ByteArray(ThoroughProfile)\r\ngamePath=@ByteArray({})\r\n",
        game_fwd.replace('/', "\\\\")
    );
    write_file(&mo2.join("ModOrganizer.ini"), mo2_ini.as_bytes());
    let fake_docs = base.join("CDocuments");
    let fake_local = base.join("CLocalAppData");
    svc.documents_dir = fake_docs.clone();
    svc.local_appdata_dir = fake_local.clone();
    let c_drive = fake_docs
        .join("My Games")
        .join("Skyrim Special Edition");
    write_file(&c_drive.join("Skyrim.ini"), b"[General]\nKeep=1\n");
    write_file(&c_drive.join("Saves/deep.ess"), b"deep");
    let local_game = fake_local.join("Skyrim Special Edition");
    write_file(&local_game.join("SKSE/skse64.log"), b"local-thorough");

    let ev = svc.handle_command(AppCommand::ImportMo2Instance {
        source: mo2.to_string_lossy().to_string(),
        thorough: true,
    });
    assert!(error_text_opt(&ev).is_none(), "{ev:?}");
    assert!(!mo2.exists(), "彻底导入后应删除原 MO2 文件夹");
    assert!(!c_drive.exists(), "彻底导入后应删除 C 盘游戏文档目录");
    assert!(!local_game.exists(), "彻底导入后应删除 C 盘本地游戏数据目录");
    let copied = f.root.clone();
    assert_eq!(fs::read(copied.join("mods/ThoroughMod/file.txt")).unwrap(), b"t");
    assert_eq!(
        fs::read(f.root.join("instance/MO2-MO2 Thorough/game-config/Skyrim.ini")).unwrap(),
        b"[General]\nKeep=1\n"
    );
    assert_eq!(fs::read(copied.join("profiles/ThoroughProfile/saves/deep.ess")).unwrap(), b"deep");
    assert_eq!(
        fs::read(copied.join("profiles/ThoroughProfile/localdata/SKSE/skse64.log")).unwrap(),
        b"local-thorough"
    );
    assert!(!f
        .root
        .join("instance/MO2-MO2 Thorough/game-config")
        .join("profiles")
        .exists());
    assert!(!copied.join("profiles/ThoroughProfile/Skyrim.ini").exists());
    let manager = instance_event(&ev);
    assert!(manager
        .instances
        .iter()
        .any(|i| i.name == "MO2-MO2 Thorough"));
    let _ = mossc_vfs::remove_tree_fast(&base);
}











fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap().flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            fs::copy(&from, &to).unwrap();
        }
    }
}

#[test]
fn add_and_remove_executable_updates_instance_profile_and_settings() {
    let f = Fixture::new();
    let mut svc = f.open();
    let game_dir = normalize_windows_path_str(&f.root.join("game").to_string_lossy());
    let tool_exe = f.root.join("Tools/NewTool.exe");
    write_file(&tool_exe, b"fake exe");
    let tool_bin = normalize_windows_path_str(&tool_exe.to_string_lossy());

    // 空标题 / 空路径 / 重名均被拒绝且不写盘
    let before_ini = fs::read(f.root.join("instance/SkyrimSE/MOSSC.ini")).unwrap();
    let err = error_text(&svc.handle_command(AppCommand::AddExecutable {
        title: "   ".into(),
        binary: tool_bin.clone(),
        arguments: String::new(),
        working_directory: game_dir.clone(),
        output_mod: None,
    }));
    assert!(err.contains("标题"), "{err}");
    let err = error_text(&svc.handle_command(AppCommand::AddExecutable {
        title: "NewTool".into(),
        binary: "  ".into(),
        arguments: String::new(),
        working_directory: game_dir.clone(),
        output_mod: None,
    }));
    assert!(err.contains("路径"), "{err}");
    let err = error_text(&svc.handle_command(AppCommand::AddExecutable {
        title: "SKSE".into(),
        binary: tool_bin.clone(),
        arguments: String::new(),
        working_directory: game_dir.clone(),
        output_mod: None,
    }));
    assert!(err.contains("同名"), "{err}");
    assert_eq!(fs::read(f.root.join("instance/SkyrimSE/MOSSC.ini")).unwrap(), before_ini);

    // 新增程序并绑定自定义输出模组
    let events = svc.handle_command(AppCommand::AddExecutable {
        title: "NewTool".into(),
        binary: tool_bin.clone(),
        arguments: "-run".into(),
        working_directory: game_dir.clone(),
        output_mod: Some("T06-Pandora Output".into()),
    });
    let s = state_event(&events);
    assert_eq!(s.executables.len(), 3);
    assert_eq!(s.executables[2].title, "NewTool");
    assert_eq!(s.executables[2].binary, tool_bin);
    assert_eq!(s.executables[2].arguments, "-run");
    assert_eq!(
        s.custom_overwrites.get("NewTool").map(String::as_str),
        Some("T06-Pandora Output")
    );
    let ini = read_text(&f.root.join("instance/SkyrimSE/MOSSC.ini"));
    assert!(ini.contains("NewTool"), "{ini}");
    assert!(ini.contains("size=3"), "{ini}");
    let parsed = ProfileSettingsFile::parse(&fs::read(f.uk().join("settings.ini")).unwrap()).unwrap();
    assert_eq!(parsed.custom_overwrite_for("NewTool").as_deref(), Some("T06-Pandora Output"));

    // 新增编辑框：路径预填并自动生成不重名的标题
    let events = svc.handle_command(AppCommand::NewExecutable {
        binary: Some(tool_bin.clone()),
    });
    match &events[0] {
        AppEvent::ExecutableEditor(data) => {
            assert_eq!(data.index, None);
            assert_eq!(data.title, "NewTool (2)");
            assert_eq!(data.binary, tool_bin);
            assert_eq!(
                normalize_windows_path_str(&data.working_directory),
                normalize_windows_path_str(&f.root.join("Tools").to_string_lossy())
            );
        }
        other => panic!("expected ExecutableEditor, got {other:?}"),
    }

    // 从数据页 .exe 打开新增编辑框
    let data_exe = f.root.join("game/Data/Tools/GameTool.exe");
    write_file(&data_exe, b"MZ tool");
    let events = svc.handle_command(AppCommand::NewExecutableFromData {
        path: "Tools/GameTool.exe".into(),
        source: "游戏本体".into(),
    });
    match &events[0] {
        AppEvent::ExecutableEditor(data) => {
            assert_eq!(data.index, None);
            assert_eq!(data.title, "GameTool");
            assert!(data.binary.ends_with("GameTool.exe"), "{}", data.binary);
        }
        other => panic!("expected ExecutableEditor, got {other:?}"),
    }

    // 选中新程序后卸载：配置、profile 输出映射与 settings 选中项回退均生效，磁盘文件保留
    let _ = svc.handle_command(AppCommand::SelectExecutable(2));
    assert_eq!(svc.state().selected_executable_title, "NewTool");
    let events = svc.handle_command(AppCommand::RemoveExecutable(2));
    let s = state_event(&events);
    assert_eq!(s.executables.len(), 2);
    assert_eq!(s.selected_executable_title, "SKSE");
    assert!(!s.custom_overwrites.contains_key("NewTool"));
    let ini = read_text(&f.root.join("instance/SkyrimSE/MOSSC.ini"));
    assert!(!ini.contains("NewTool"), "{ini}");
    assert!(ini.contains("size=2"), "{ini}");
    let parsed = ProfileSettingsFile::parse(&fs::read(f.uk().join("settings.ini")).unwrap()).unwrap();
    assert_eq!(parsed.custom_overwrite_for("NewTool"), None);
    assert!(read_text(&f.root.join("settings.toml")).contains("executable = \"SKSE\""));
    assert!(tool_exe.is_file(), "卸载程序不应删除磁盘文件");
    assert!(error_text(&svc.handle_command(AppCommand::RemoveExecutable(99))).contains("无效"));
}

#[test]
fn save_settings_directory_override_applies_to_separate_data_root_instance() {
    let f = Fixture::new();
    let alt = f.root.join("AltData");
    fs::create_dir_all(alt.join("mods")).unwrap();
    fs::create_dir_all(alt.join("overwrite")).unwrap();
    copy_tree(&f.root.join("profiles/UK"), &alt.join("profiles/UK"));
    let ini_path = f.root.join("instance/SkyrimSE/MOSSC.ini");
    let old_base = normalize_windows_path_str(&f.root.to_string_lossy());
    let new_base = normalize_windows_path_str(&alt.to_string_lossy());
    let raw = read_text(&ini_path);
    let updated = raw.replace(
        &format!("base_directory={old_base}"),
        &format!("base_directory={new_base}"),
    );
    assert_ne!(updated, raw, "夹具应包含基础 base_directory 行");
    fs::write(&ini_path, updated).unwrap();

    let mut svc = f.open();
    assert_eq!(
        normalize_windows_path_str(&svc.state().mods_dir.to_string_lossy()),
        normalize_windows_path_str(&alt.join("mods").to_string_lossy())
    );
    let new_mods = alt.join("NewMods");
    let new_over = alt.join("NewOverwrite");
    let current_ini = normalize_windows_path_str(&svc.state().instance_path.to_string_lossy());
    let events = svc.handle_command(AppCommand::SaveSettings {
        mods_dir: new_mods.to_string_lossy().to_string(),
        overwrite_dir: new_over.to_string_lossy().to_string(),
        instance_ini: current_ini,
        theme: "blue".into(),
        language: "zh-CN".into(),
        nexus_username: String::new(),
        nexus_api_key: String::new(),
        show_download_details: true,
        compact_download_list: false,
        collapse_separators_on_start: true,
        show_unmanaged_mods: true,
        show_dirty_plugin_flags: true,
    });
    assert!(
        events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已保存"))),
        "events = {events:?}"
    );
    assert_eq!(
        normalize_windows_path_str(&svc.state().mods_dir.to_string_lossy()),
        normalize_windows_path_str(&new_mods.to_string_lossy())
    );
    assert_eq!(
        normalize_windows_path_str(&svc.state().overwrite_dir.to_string_lossy()),
        normalize_windows_path_str(&new_over.to_string_lossy())
    );
    let ini = read_text(&ini_path);
    assert!(ini.contains("mods_directory="), "{ini}");
    assert!(ini.contains("overwrite_directory="), "{ini}");
    assert!(new_mods.is_dir() && new_over.is_dir(), "保存时应自动创建目录");
    let saved = LauncherSettings::load(&f.root).unwrap();
    assert!(saved.mods_dir.is_empty(), "独立数据根不应写入全局 mods_dir：{}", saved.mods_dir);
    assert!(saved.overwrite_dir.is_empty());
    let events = svc.handle_command(AppCommand::LoadSettings);
    let info = match &events[0] {
        AppEvent::Settings(s) => s.clone(),
        other => panic!("应返回 Settings，实际 {other:?}"),
    };
    assert!(info.mods_dir.ends_with("NewMods"), "{}", info.mods_dir);
    assert!(info.overwrite_dir.ends_with("NewOverwrite"), "{}", info.overwrite_dir);
}

#[test]
fn plugin_batch_toggle_and_move_keep_relative_order() {
    let f = Fixture::new();
    let low = f.root.join("Mod/mods/LowMod");
    write_file(&low.join("ExtraA.esp"), &tes4(0));
    write_file(&low.join("ExtraB.esp"), &tes4(0));
    write_file(&low.join("DisabledPlugin.esp"), &tes4(0));
    write_file(
        &f.uk().join("loadorder.txt"),
        b"# loadorder\nSkyrim.esm\nUpdate.esm\nDawnguard.esm\nHearthFires.esm\nDragonborn.esm\nHighMod.esp\nExtraA.esp\nExtraB.esp\nDisabledPlugin.esp\n",
    );
    write_file(
        &f.uk().join("plugins.txt"),
        b"# plugins\n*HighMod.esp\nExtraA.esp\nExtraB.esp\nDisabledPlugin.esp\n",
    );
    let mut svc = f.open();
    assert!(!svc.state().plugin_by_name("ExtraA.esp").unwrap().missing);
    assert!(!svc.state().plugin_by_name("ExtraA.esp").unwrap().active);

    // 批量启用：强制/缺失/不存在项自动跳过
    let events = svc.handle_command(AppCommand::SetPluginsEnabled {
        names: vec![
            "ExtraA.esp".into(),
            "ExtraB.esp".into(),
            "Skyrim.esm".into(),
            "不存在.esp".into(),
        ],
        enabled: true,
    });
    assert!(
        events.iter().any(|e| matches!(e, AppEvent::Status(m) if m.contains("已批量启用 2 个插件"))),
        "events = {events:?}"
    );
    let s = state_event(&events);
    assert!(s.plugin_by_name("ExtraA.esp").unwrap().active);
    assert!(s.plugin_by_name("ExtraB.esp").unwrap().active);
    let ptx = read_text(&f.uk().join("plugins.txt"));
    assert!(ptx.contains("*ExtraA.esp"), "{ptx}");
    assert!(ptx.contains("*ExtraB.esp"), "{ptx}");

    // 批量禁用
    let events = svc.handle_command(AppCommand::SetPluginsEnabled {
        names: vec!["ExtraA.esp".into(), "ExtraB.esp".into()],
        enabled: false,
    });
    let s = state_event(&events);
    assert!(!s.plugin_by_name("ExtraA.esp").unwrap().active);
    assert!(!s.plugin_by_name("ExtraB.esp").unwrap().active);
    let ptx = read_text(&f.uk().join("plugins.txt"));
    assert!(ptx.contains("\nExtraA.esp"), "{ptx}");
    assert!(ptx.contains("\nExtraB.esp"), "{ptx}");

    // 批量拖拽：把 ExtraA、ExtraB 移到 HighMod 之前，相对顺序不变
    let target = svc
        .state()
        .plugins
        .iter()
        .position(|p| p.name == "HighMod.esp")
        .unwrap();
    let events = svc.handle_command(AppCommand::MovePlugins {
        names: vec!["ExtraA.esp".into(), "ExtraB.esp".into(), "Skyrim.esm".into()],
        to: target,
    });
    let s = state_event(&events);
    let pos = |name: &str| s.plugins.iter().position(|p| p.name == name).unwrap();
    assert!(pos("ExtraA.esp") < pos("ExtraB.esp"), "应保持所选插件的相对顺序");
    assert!(pos("ExtraB.esp") < pos("HighMod.esp"));
    assert!(pos("Skyrim.esm") < pos("ExtraA.esp"), "强制主文件应保持原位");
    let lo = read_text(&f.uk().join("loadorder.txt"));
    let lines: Vec<&str> = lo.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).collect();
    assert_eq!(
        &lines[5..9],
        &["ExtraA.esp", "ExtraB.esp", "HighMod.esp", "DisabledPlugin.esp"]
    );

    // 目标在所选内或位于强制/缺失行时拒绝
    let events = svc.handle_command(AppCommand::MovePlugins {
        names: vec!["ExtraA.esp".into()],
        to: svc.state().plugins.iter().position(|p| p.name == "ExtraA.esp").unwrap(),
    });
    assert!(error_text(&events).contains("已在所选"));
    let events = svc.handle_command(AppCommand::MovePlugins {
        names: vec!["ExtraA.esp".into()],
        to: 0,
    });
    assert!(error_text(&events).contains("不参与拖拽"));
}

#[test]
fn data_preview_resolves_sources_and_reads_text_image_and_binary() {
    let f = Fixture::new();
    let high = f.root.join("Mod/mods/HighMod");
    write_file(&high.join("notes.txt"), "第一行\n第二行\n".as_bytes());
    write_file(&high.join("Preview.png"), b"\x89PNG\r\n\x1a\nfake");
    write_file(&high.join("blob.dat"), b"MZ\x90\x00abc");
    write_file(&f.root.join("overwrite/ow.ini"), b"[General]\nkey=1\n");
    let mut svc = f.open();

    // 文本（模组来源）
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "notes.txt".into(),
        source: "HighMod".into(),
    });
    match &events[0] {
        AppEvent::DataPreview(d) => {
            assert_eq!(d.kind, DataPreviewKind::Text);
            assert_eq!(d.text.as_deref(), Some("第一行\n第二行\n"));
            assert!(!d.truncated);
            assert!(!d.is_program);
            assert_eq!(
                normalize_windows_path_str(&d.full_path),
                normalize_windows_path_str(&high.join("notes.txt").to_string_lossy()),
                "{}",
                d.full_path
            );
        }
        other => panic!("expected DataPreview, got {other:?}"),
    }
    // 图片（按扩展名交给界面渲染）
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "Preview.png".into(),
        source: "HighMod".into(),
    });
    match &events[0] {
        AppEvent::DataPreview(d) => assert_eq!(d.kind, DataPreviewKind::Image),
        other => panic!("expected DataPreview, got {other:?}"),
    }
    // 二进制（十六进制摘要）
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "blob.dat".into(),
        source: "HighMod".into(),
    });
    match &events[0] {
        AppEvent::DataPreview(d) => {
            assert_eq!(d.kind, DataPreviewKind::Binary);
            assert!(d.hex.as_deref().unwrap_or("").contains("4D 5A 90 00"), "{:?}", d.hex);
        }
        other => panic!("expected DataPreview, got {other:?}"),
    }
    // Overwrite 来源与游戏本体 Data 来源
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "ow.ini".into(),
        source: "Overwrite".into(),
    });
    assert!(matches!(&events[0], AppEvent::DataPreview(d) if d.kind == DataPreviewKind::Text));
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "DataFile.txt".into(),
        source: "游戏本体".into(),
    });
    assert!(matches!(&events[0], AppEvent::DataPreview(d) if d.text.as_deref() == Some("data")));

    // 路径穿越与空来源拒绝
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "../evil.txt".into(),
        source: "HighMod".into(),
    });
    assert!(error_text(&events).contains("无效"));
    let events = svc.handle_command(AppCommand::LoadDataPreview {
        path: "notes.txt".into(),
        source: "  ".into(),
    });
    assert!(error_text(&events).contains("来源"));
}

#[test]
fn nexus_mod_id_treats_zero_as_missing() {
    use crate::model::mod_id_from_raw;
    // MO2 占位 meta.ini 的 modid=0 不是有效 N 网 ID，必须视为空。
    assert_eq!(mod_id_from_raw(Some("0"), None), None);
    assert_eq!(mod_id_from_raw(Some("000"), Some("https://www.nexusmods.com/skyrimspecialedition/mods/0")), None);
    assert_eq!(mod_id_from_raw(Some(""), None), None);
    assert_eq!(mod_id_from_raw(Some("123"), None), Some("123".into()));
    assert_eq!(
        mod_id_from_raw(
            None,
            Some("https://www.nexusmods.com/skyrimspecialedition/mods/456?tab=files")
        ),
        Some("456".into())
    );
}
