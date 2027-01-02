//! S4 无头界面集成测试：真实 GPUI 窗口（无头，不开真实 GUI）渲染 MOSSC 主界面并驱动交互。
//!
//! 注意：测试模块不能 `use gpui_kit::*;`，否则会把 GPUI 的 `test` 属性宏 glob 进来，
//! 遮蔽 Rust 内置的 `#[test]`（GPUI Kit 文档明确提醒这一点）。

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui_kit::base::Root;
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, ElementId, Entity, Role, TestAppContext, WindowBounds, WindowHandle, px, size,
};

use mossc_ui::{
    ActiveDialog, DropdownKind, MainTab, MosscWindow, PendingAction, PluginGroup, SummaryHover,
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture {
    root: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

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

/// 带 HEDR + MAST 子记录的最小 TES4 插件，用于依赖检查界面测试。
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

fn fixture() -> Fixture {
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!("mossc-ui-it-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let game = root.join("game");
    let mods = root.join("Mod/mods");
    let tools = root.join("Tools");
    write(&tools.join("SKSE.exe"), b"fake");
    write(&tools.join("Pandora.exe"), b"fake");
    // 外部 Agent 发现夹具：仅放一个占位文件用于验证应用列表展示，不复制或执行任何系统程序。
    let fake_agent = root.join("agents/Doubao/app/Doubao.exe");
    fs::create_dir_all(fake_agent.parent().unwrap()).unwrap();
    write(&fake_agent, b"fake");
    for m in ["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm"] {
        write(&game.join("Data").join(m), &tes4(1));
    }
    write(&game.join("Data/DataFile.txt"), b"data");
    write(&game.join("Data/Skyrim.esm.bsa"), b"bsa0");
    write(&mods.join("LowMod/textures/a.dds"), b"low");
    write(&mods.join("HighMod/Textures/A.dds"), b"high");
    write(&mods.join("HighMod/HighMod.esp"), &tes4(0));
    write(&mods.join("HighMod/meta.ini"), b"[General]\nversion=1.0\nnewestVersion=1.0\nnotes=high note\n");
    write(&mods.join("DisabledMod/meta.ini"), b"[General]\nversion=1.0\nnewestVersion=2.0\n");
    write(&mods.join("HighMod/HighMod.bsa"), b"bsa1");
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
    Fixture { root }
}

fn open_mossc_window_raw(
    cx: &mut TestAppContext,
    root: PathBuf,
) -> (WindowHandle<Root>, Entity<MosscWindow>) {
    let content = Rc::new(RefCell::new(None));
    let slot = content.clone();
    let window = cx.open_window(size(px(1560.), px(980.)), move |window, cx| {
        let view = cx.new(|cx| MosscWindow::new_with_root(root.clone(), window, cx));
        *slot.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = content.borrow_mut().take().expect("窗口构建闭包已执行");
    (window, view)
}

/// 兼容既有交互测试：启动默认折叠分组符，这里显式展开以便各用例操作全部模组行。
fn open_mossc_window(
    cx: &mut TestAppContext,
    root: PathBuf,
) -> (WindowHandle<Root>, Entity<MosscWindow>) {
    let (window, view) = open_mossc_window_raw(cx, root);
    let _ = cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |v, cx| v.expand_all_separators_for_test(cx));
    });
    (window, view)
}

#[gpui_kit::test]
fn chinese_window_uses_light_theme_and_renders_real_state(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let (is_dark, font_family, font_size, radius, radius_lg, primary, surface) =
        cx.update(|cx| {
            let theme = Theme::global(cx);
            (
                theme.is_dark(),
                theme.font_family.to_string(),
                theme.font_size,
                theme.radius,
                theme.radius_lg,
                theme.colors.primary,
                theme.colors.background,
            )
        });
    assert!(!is_dark, "主窗口应固定为 Material 3 浅色主题");
    assert_eq!(font_family, "Microsoft YaHei UI");
    assert_eq!(font_size, px(14.));
    assert_eq!(radius, px(12.), "MD3 medium 形状圆角 12px");
    assert_eq!(radius_lg, px(28.), "MD3 extra-large 对话框圆角 28px");
    assert_eq!(
        primary,
        gpui_kit::component::try_parse_color("#2563EB").unwrap(),
        "组件主色统一为蓝色主题强调色（theme::palette::ACCENT_COLOR）"
    );
    assert_eq!(
        surface,
        gpui_kit::component::try_parse_color("#FFFFFF").unwrap(),
        "浅色系主题统一为白底（theme::palette::PANE）"
    );

    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let status = window.find("mossc-status");
        assert_eq!(status.role(), Some(Role::Status));
        assert!(status.label().unwrap_or("").contains("就绪：profile UK"), "{:?}", status.label());
        assert_eq!(window.find("active-mod-count").label(), Some("2"));
        // 顶栏“点赞 / 收藏 / 关注”尚未接入 N 网真实接口，已整组隐藏，避免误导。
        assert!(window.try_find("tb-like").is_none(), "点赞按钮应已隐藏");
        assert!(window.try_find("tb-favorite").is_none(), "收藏按钮应已隐藏");
        assert!(window.try_find("tb-follow").is_none(), "关注按钮应已隐藏");
        assert!(window.try_find("topbar-endorse").is_none(), "社交按钮容器应已移除");
        window.find("tb-settings");

        // 左侧虚拟列表：普通模组/分组符/Overwrite 均出现
        for id in [
            "mod-row-HighMod",
            "mod-row-LowMod",
            "mod-row-DisabledMod",
            "mod-row-分组_separator",
            "mod-row-ExtraMod",
            "mod-row-Overwrite",
        ] {
            window.find(id);
        }
        // 备注 / 版本分列显示（来自 meta.ini，不再把版本塞进备注列）
        assert_eq!(window.find("mod-version-HighMod").label(), Some("1.0"));
        assert_eq!(window.find("mod-notes-HighMod").label(), Some("high note"));
        assert_eq!(window.find("mod-version-LowMod").label(), Some("—"));
        // Overwrite 底部行不再显示输出目录路径
        assert!(
            window.try_find("mod-notes-Overwrite").is_none(),
            "Overwrite 行不应再渲染路径备注"
        );
        // 右侧插件列表
        for id in [
            "plugin-row-HighMod.esp",
            "plugin-row-Skyrim.esm",
            "plugin-row-Dawnguard.esm",
        ] {
            window.find(id);
        }
        // 初始未选中：不显示冲突关系
        let v = view.read(cx);
        assert!(v.selected_mod().is_none());
        assert_eq!(v.visible_mod_names().len(), 7, "6 条 modlist 行 + Overwrite");
        assert_eq!(v.visible_mod_names().last().map(String::as_str), Some("Overwrite"));
        assert!(v.service().is_some());
    });
}

#[gpui_kit::test]
fn select_mod_and_plugin_are_linked_with_conflict_visuals(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);

        window.click("mod-row-HighMod", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert_eq!(v.selected_mod(), Some("HighMod"));
            assert!(v.selected_plugin().is_none());
            let low = v.visual_for_mod("LowMod").unwrap();
            assert_eq!(low.relation, 1, "选中 HighMod 覆盖 LowMod → LowMod 行为被覆盖（绿色）");
            assert!(low.is_related);
            let high = v.visual_for_mod("HighMod").unwrap();
            assert!(high.selected);
            assert_eq!(high.wins, 1);
            assert!(v.status_text().contains("已选择模组「HighMod」"), "{}", v.status_text());
        }
        assert!(window.find("mossc-status").label().unwrap_or("").contains("已选择模组「HighMod」"));

        // 点击右侧插件 → 选中插件并高亮来源模组
        window.click("plugin-row-HighMod.esp", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert_eq!(v.selected_plugin(), Some("HighMod.esp"));
            assert_eq!(v.selected_mod(), Some("HighMod"));
            assert!(v.status_text().contains("来自模组「HighMod」"), "{}", v.status_text());
        }

        // 切换模组启停：点击 LowMod 的圆点（写入临时 fixture 的 modlist.txt）
        window.click("mod-toggle-LowMod", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            let st = v.state().unwrap();
            let low = st.mods.iter().find(|m| m.name == "LowMod").unwrap();
            assert!(!low.active, "LowMod 应已禁用");
            assert_eq!(window.find("active-mod-count").label(), Some("1"));
            assert!(!window.find("mossc-status").label().unwrap_or("").contains("错误"));
        }
        // 恢复
        window.click("mod-toggle-LowMod", cx);
        window.render_frame(cx);
        assert_eq!(window.find("active-mod-count").label(), Some("2"));

        // 切换插件启停
        window.click("plugin-toggle-HighMod.esp", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            let st = v.state().unwrap();
            let p = st.plugins.iter().find(|p| p.name == "HighMod.esp").unwrap();
            assert!(!p.active);
        }
        window.click("plugin-toggle-HighMod.esp", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            let st = v.state().unwrap();
            assert!(st.plugins.iter().find(|p| p.name == "HighMod.esp").unwrap().active);
        }
    });
}

#[gpui_kit::test]
fn separator_collapses_in_session_and_new_separator_dialog_writes_only_on_ok(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let modlist_path = root.join("profiles/UK/modlist.txt");
    let before = fs::read(&modlist_path).unwrap();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(view.read(cx).visible_mod_names().iter().any(|n| n == "ExtraMod"));

        // 折叠分组：按界面显示顺序，分组符之后的模组（DisabledMod/LowMod/HighMod）隐藏，
        // 其上方的 DLC/ExtraMod 保留，Overwrite 恒在末尾；不写盘。
        window.click("sep-fold-分组_separator", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            let names = v.visible_mod_names();
            for hidden in ["DisabledMod", "LowMod", "HighMod"] {
                assert!(!names.iter().any(|n| n == hidden), "折叠后应隐藏 {hidden}：{names:?}");
            }
            for kept in ["DLC: Dawnguard.esm", "ExtraMod", "分组_separator", "Overwrite"] {
                assert!(names.iter().any(|n| n == kept), "折叠后应保留 {kept}：{names:?}");
            }
            assert_eq!(names.last().map(String::as_str), Some("Overwrite"));
            assert_eq!(fs::read(&modlist_path).unwrap(), before, "折叠仅会话态，不改写 modlist.txt");
        }
        // 展开
        window.click("sep-fold-分组_separator", cx);
        window.render_frame(cx);
        assert!(view.read(cx).visible_mod_names().iter().any(|n| n == "ExtraMod"));

        // 新建分组符对话框：取消不写盘（三点菜单 → 创建分组符…）
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-create-separator", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::NewSeparator)));
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert_eq!(fs::read(&modlist_path).unwrap(), before);

        // 再开 → 输入名称 → 确认：仅新增一行 _separator
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-create-separator", cx);
        window.render_frame(cx);
        window.click("sep-name-input", cx);
        window.input("新组", cx);
        window.click("ok", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert!(v.active_dialog().is_none());
            let names = v.visible_mod_names();
            assert!(names.iter().any(|n| n == "新组_separator"), "应新增分组符：{names:?}");
            let after = fs::read_to_string(&modlist_path).unwrap();
            assert!(after.contains("新组_separator"), "{after}");
            assert!(!v.status_is_error(), "{}", v.status_text());
        }
    });
}

#[gpui_kit::test]
fn tabs_dropdowns_and_launch_confirm_cancel(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let settings_path = root.join("settings.toml");
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);

        // 切换标签：数据 / 存档 / 下载 / 启动诊断 / 封装包 / 插件
        window.click("tab-data", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_tab(), MainTab::Data);
        // 虚拟目录树：默认只显示根级条目，文件夹折叠；点击后展开下一层。
        window.find("data-node-textures");
        window.find("data-node-datafile.txt");
        window.find("data-node-test.txt");
        window.click("data-node-textures", cx);
        window.render_frame(cx);
        window.find("data-node-textures/a.dds");

        window.click("tab-saves", cx);
        window.render_frame(cx);
        window.find("save-row-0");
        window.find("btn-backup-saves");

        window.click("tab-downloads", cx);
        window.render_frame(cx);
        window.find("download-row-0");

        window.click("tab-packages", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_tab(), MainTab::Packages);
        window.find("archive-row-0");
        window.find("archive-row-1");

        window.click("tab-launch-diag", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_tab(), MainTab::LaunchDiag);
        {
            let v = view.read(cx);
            assert!(v.launch_diag_text().contains("尚未建立 USVFS 会话"), "{}", v.launch_diag_text());
        }
        window.find("launch-diag-text");

        window.click("tab-plugins", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_tab(), MainTab::Plugins);

        // 可执行程序下拉：只负责选择 Pandora，不直接启动
        window.click("exe-dropdown", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Executable));
        window.click("dropdown-exe-1", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert!(v.open_dropdown_kind().is_none());
            assert_eq!(v.state().unwrap().selected_executable, Some(1));
            assert!(v.active_dialog().is_none());
            assert!(!v.status_is_error(), "{}", v.status_text());
        }

        // 点击启动按钮：直接进入启动链路，不再弹出“确认启动”对话框；
        // fixture 的可执行文件是假字节，在创建 USVFS 前被 PE 校验拦截并报错。
        window.click("btn-run", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert!(v.active_dialog().is_none(), "不应再弹出启动确认框");
            assert!(v.status_text().contains("不是有效的 Windows"), "{}", v.status_text());
            assert!(v.status_is_error());
            assert_eq!(v.service().unwrap().phase(), mossc_app::Phase::Editing);
            assert!(!v.is_ui_paused());
        }

        // 配置档案下拉：切到 Other（临时 fixture 写 settings.toml）
        let before = fs::read(&settings_path).unwrap();
        window.click("profile-dropdown", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Profile));
        window.click("dropdown-profile-click-Other", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert_eq!(v.state().unwrap().profile_name, "Other");
            assert_ne!(fs::read(&settings_path).unwrap(), before, "切 profile 应保存 settings.toml");
        }
        // 再切回 UK：验证每一项独立命中（不存在整块浮层覆盖点击）
        window.click("profile-dropdown", cx);
        window.render_frame(cx);
        window.click("dropdown-profile-click-UK", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).state().unwrap().profile_name, "UK");
    });
}

#[gpui_kit::test]
fn confirm_dialogs_delete_download_and_clean_overwrite(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("tab-downloads", cx);
        window.render_frame(cx);

        window.click("delete-download-0", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::Confirm(PendingAction::DeleteDownload(_)))
        ));
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(root.join("downloads/foo.zip").exists(), "取消不应删除下载");

        window.click("delete-download-0", cx);
        window.render_frame(cx);
        let first_download = view.read(cx).state().unwrap().downloads[0].name.clone();
        window.click("ok", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert!(!root.join("downloads").join(&first_download).exists());
            assert!(!root.join("downloads_trash").exists());
            let st = v.state().unwrap();
            assert!(!st.downloads.iter().any(|d| d.name == first_download));
            assert!(!v.status_is_error(), "{}", v.status_text());
        }

        // Overwrite 右键菜单不易在无头测试触发；通过列表选中 Overwrite 后确认对话框入口由
        // 单元测试覆盖，这里验证 Overwrite 行可见且状态正确。
        window.click("tab-plugins", cx);
        window.render_frame(cx);
        window.find("mod-row-Overwrite");
    });
}

#[gpui_kit::test]
fn context_menu_warnings_and_toolbar_dropdowns_are_real_overlays(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let any = gpui_kit::AnyWindowHandle::from(window);
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        // 顶栏左侧实例显示框 → 下拉只负责切换实例；管理入口保留在左侧栏“管理实例”。
        window.find("instance-dropdown");
        window.find("profile-dropdown");
        window.find("app-version");
        window.click("instance-dropdown", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Instance));
        window.find("dropdown-panel-instance");
        window.find("dropdown-instance-SkyrimSE");
        window.click("dropdown-backdrop", cx);
        window.render_frame(cx);
        assert!(view.read(cx).open_dropdown_kind().is_none());

        // 配置档案下拉 → 真下拉浮层（位于顶栏实例框右侧）；点外部遮罩关闭
        window.click("profile-dropdown", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Profile));
        window.find("dropdown-panel-profile");
        window.click("dropdown-backdrop", cx);
        window.render_frame(cx);
        assert!(view.read(cx).open_dropdown_kind().is_none());

        // 可执行程序下拉 → 真下拉浮层
        window.click("exe-dropdown", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Executable));
        window.find("dropdown-panel-exe");
        window.click("dropdown-backdrop", cx);
        window.render_frame(cx);

        // 通知按钮 → 警告列表浮层（当前无警告显示明确空态）
        window.click("tb-bell", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Warnings));
        window.find("dropdown-panel-warnings");
        window.click("dropdown-backdrop", cx);
        window.render_frame(cx);

        // “安装模组”改为系统资源管理器风格文件夹选择窗口（无头测试不实际弹出真实系统窗口，仅确认按钮存在）。
        window.find("tb-install");

        // 管理实例 → 实例管理器弹窗（含创建新实例、切换实例按钮；不再内嵌“管理档案”）
        window.click("sb-manage", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::InstanceManager)));
        window.find("instance-row-SkyrimSE");
        window.find("instance-btn-create");
        window.find("instance-btn-switch");
        window.find("instance-btn-ini-skyrim");
        window.find("instance-btn-ini-prefs");
        window.find("instance-btn-ini-custom");
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 管理档案入口在管理实例上方 → 配置档案管理器弹窗（列表/五个操作/三个开关/选择）
        let manage_profiles = window.find("sb-manage-profiles");
        assert_eq!(manage_profiles.label(), Some("管理档案"));
        window.click("sb-manage-profiles", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::ProfileManager)));
        window.find("profile-row-UK");
        for id in [
            "profile-btn-create",
            "profile-btn-copy",
            "profile-btn-remove",
            "profile-btn-rename",
            "profile-opt-localsaves",
            "profile-opt-localsettings",
            "profile-opt-autoarchive",
            "profile-btn-select",
        ] {
            window.find(id);
        }
        assert!(window.try_find("profile-btn-ini-skyrim").is_none());
        assert!(window.try_find("profile-btn-transfer").is_none());
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 管理文件 → 打开文件夹菜单（11 项 + 分隔线）；已移除旧的“浏览模组”和“执行工具”入口
        window.click("sb-manage-files", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::ManageFiles));
        window.find("dropdown-panel-manage-files");
        for id in [
            "manage-files-game",
            "manage-files-mygames",
            "manage-files-ini",
            "manage-files-instance",
            "manage-files-mods",
            "manage-files-profiles",
            "manage-files-downloads",
            "manage-files-themes",
            "manage-files-languages",
            "manage-files-plugins",
            "manage-files-logs",
        ] {
            window.find(id);
        }
        assert!(window.try_find("sb-browse").is_none());
        assert!(window.try_find("sb-tools").is_none());
        window.click("dropdown-backdrop", cx);
        window.render_frame(cx);
        assert!(view.read(cx).open_dropdown_kind().is_none());

        // 顶栏旧菜单已移除；“声明”位于 N 网按钮右侧，点击直接打开开源协议/感谢声明/说明文档
        assert!(window.try_find("menu-file").is_none());
        assert!(window.try_find("menu-view").is_none());
        assert!(window.try_find("menu-tools").is_none());
        assert!(window.try_find("menu-help").is_none());
        let statement_btn = window.find("tb-statement");
        assert_eq!(statement_btn.label(), Some("声明"));
        window.click("tb-statement", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::About)));
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
    });

    // 右键模组行：ContextMenu 的菜单实体在 deferred 回调中创建，需要在窗口更新外
    // 运行 GPUI 任务调度（run_until_parked）后再画下一帧。
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.right_click("mod-row-LowMod", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        let popup = window.find("popup-menu");
        let row = window.find("mod-row-LowMod").bounds();
        let menu = popup.bounds();
        // 右键菜单按鼠标位置锚定：菜单左上角应出现在被点击行的中心附近，并自动收进窗口。
        assert!(
            (menu.origin.x - row.center().x).abs() <= px(24.)
                && (menu.origin.y - row.center().y).abs() <= px(24.),
            "右键菜单应贴近点击位置：row={row:?} menu={menu:?}"
        );
        // 右键菜单已移除“禁用/启用模组”和“版本备注”：第二项为「重新命名」。
        // 键盘选中第二项并确认应打开重命名对话框，而不是改动启停状态。
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(view.read(cx).active_dialog(), Some(ActiveDialog::RenameMod { .. })),
            "右键菜单第二项应为“重新命名”"
        );
        window.click("cancel", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            let low = v.state().unwrap().mods.iter().find(|m| m.name == "LowMod").unwrap();
            assert!(low.active, "菜单不再提供启用/禁用项，LowMod 应保持启用");
            assert!(!v.status_is_error(), "{}", v.status_text());
        }
        assert_eq!(window.find("active-mod-count").label(), Some("2"));
        // 启用/禁用改为直接点击行首圆点按钮。
        window.click("mod-toggle-LowMod", cx);
        window.render_frame(cx);
        assert_eq!(window.find("active-mod-count").label(), Some("1"));
        window.click("mod-toggle-LowMod", cx);
        window.render_frame(cx);
        assert_eq!(window.find("active-mod-count").label(), Some("2"));
    });
}

#[gpui_kit::test]
fn mod_info_optional_esp_packages_bsa_and_save_info_panel(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.right_click("plugin-row-HighMod.esp", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.find("popup-menu");
        // 第 1 项 禁用插件，第 2 项 模组信息
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::ModInfo)));
        for i in 0..9 {
            window.find(ElementId::Name(format!("mod-info-tab-{i}").into()));
        }
        // 默认“可选 ESP”页：HighMod.esp 位于可用列
        window.find("avail-esp-add-HighMod.esp");
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.click("avail-esp-add-HighMod.esp", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::ModInfo)));
        let meta = fs::read_to_string(root.join("Mod/mods/HighMod/meta.ini")).unwrap();
        assert!(meta.to_ascii_lowercase().contains("optionalesps"), "{meta}");
        let s = view.read(cx).state().unwrap();
        assert!(s.mods.iter().find(|m| m.name == "HighMod").is_some_and(|m| m.active), "ESP 停用不影响模组");
        assert!(s.plugins.iter().all(|p| !p.name.eq_ignore_ascii_case("HighMod.esp")));
        window.find("opt-esp-remove-HighMod.esp");
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        // 封装包页：压缩 BSA 按钮与 BSA 行解压按钮
        window.click("tab-packages", cx);
        window.render_frame(cx);
        window.find("btn-pack-bsa");
        window.find("archive-extract-0");
        // 存档页：每条存档行尾有红色删除按钮，点击打开确认弹窗；点击存档行展开详情区。
        window.click("tab-saves", cx);
        window.render_frame(cx);
        window.find("delete-save-0");
        window.click("delete-save-0", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_some(), "点击删除按钮应打开确认弹窗");
        window.click("cancel", cx);
        window.render_frame(cx);
        window.click("save-row-0", cx);
        window.render_frame(cx);
        window.find("save-info-panel");
    });
}

#[gpui_kit::test]
fn profile_and_instance_manager_panels_apply_changes(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        // 配置档案管理器：打开 → 创建新档案 → 输入名称 → 确认
        window.click("sb-manage-profiles", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::ProfileManager)));
        window.click("profile-btn-create", cx);
        window.render_frame(cx);
        window.click("manager-prompt-input", cx);
        window.input("Created", cx);
        window.click("profile-prompt-confirm", cx);
        window.render_frame(cx);
        assert!(root.join("profiles/Created/settings.ini").is_file());
        window.find("profile-row-Created");
        // 选择 Other → 切换专属存档开关（写回该档案 settings.ini）
        window.click("profile-row-Other", cx);
        window.render_frame(cx);
        window.click("profile-opt-localsaves", cx);
        window.render_frame(cx);
        let other_ini = fs::read_to_string(root.join("profiles/Other/settings.ini")).unwrap();
        assert!(
            other_ini.contains("LocalSaves=false"),
            "点击默认勾选的专属存档应写回 false：{other_ini}"
        );
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 实例管理器：打开 → 创建新实例 → 输入名称 → 确认 → 列表出现且不自动切换
        window.click("sb-manage", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::InstanceManager)));
        window.find("instance-philosophy-note");
        window.find("instance-what-is");
        window.find("instance-btn-switch");
        let rename_btn = window.find("instance-btn-rename");
        assert!(
            rename_btn.bounds().size.width > px(10.),
            "实例详情区域必须具有可见宽度：{:?}",
            rename_btn.bounds()
        );
        window.click("instance-btn-rename", cx);
        window.render_frame(cx);
        window.find("manager-prompt-input");
        window.click("instance-prompt-cancel", cx);
        window.render_frame(cx);
        window.click("instance-btn-create", cx);
        window.render_frame(cx);
        window.find("manager-data-dir-input");
        window.find("manager-game-path-input");
        window.click("manager-prompt-input", cx);
        window.input("AltInstance", cx);
        window.click("instance-prompt-confirm", cx);
        window.render_frame(cx);
        assert!(root.join("instance/AltInstance/MOSSC.ini").is_file());
        window.find("instance-row-AltInstance");
        assert_eq!(view.read(cx).state().unwrap().profile_name, "UK");
        window.click("ok", cx);
    });
}

#[gpui_kit::test]
fn meta_and_executable_dialogs_open_and_cancel(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        // 「编辑」按钮 → 可执行程序编辑对话框（标题/路径/参数/工作目录/输出到模组 5 字段）
        window.click("btn-edit-exe", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::Executable { index: Some(0), .. })
        ));
        // 程序配置弹窗：左侧列出全部可执行程序，右侧编辑当前项。
        window.find("exe-program-list");
        window.find("exe-list-item-0");
        window.find("exe-list-item-1");
        window.find("exe-add-program");
        window.find("exe-remove-program");
        window.click("exe-list-item-1", cx);
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).active_dialog(),
                Some(ActiveDialog::Executable { index: Some(1), .. })
            ),
            "点击左侧第二项应切换到对应程序的配置"
        );
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
    });

    // 右键 LowMod → 键盘选择第二项「重新命名」→ RenameMod 对话框
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.right_click("mod-row-LowMod", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.find("popup-menu");
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::RenameMod { .. })
        ));
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert!(!view.read(cx).status_is_error(), "{}", view.read(cx).status_text());
    });

    // 右键 LowMod → 第一项「查看模组信息…」→ 只读信息对话框；“关闭”仅关闭，不改文件
    let before = fs::read(root.join("profiles/UK/modlist.txt")).unwrap();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.right_click("mod-row-LowMod", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.find("popup-menu");
        window.press("down", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::ModInfo)
        ));
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert!(!view.read(cx).status_is_error(), "{}", view.read(cx).status_text());
    });
    assert_eq!(
        fs::read(root.join("profiles/UK/modlist.txt")).unwrap(),
        before,
        "只读信息面板不得改动 modlist.txt"
    );
    assert!(
        !root.join("Mod/mods/LowMod/meta.ini").exists(),
        "只读信息面板不得为缺失 meta.ini 的模组创建文件"
    );

    // 顶栏“设置” → 只读软件设置对话框；“关闭”后恢复
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.click("tb-settings", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::Settings)
        ));
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert!(!view.read(cx).status_is_error(), "{}", view.read(cx).status_text());
    });
}

#[gpui_kit::test]
fn executable_output_mod_input_shows_filtered_menu_and_click_selects(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.click("btn-edit-exe", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::Executable { index: Some(0), .. })
        ));
        window.click("exe-output-input", cx);
        window.input("Lo", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).exe_output_value_for_test(cx), "Lo");
        assert!(view.read(cx).exe_output_suggest_open_for_test(), "输入后应展开联想菜单");
        window.find("exe-output-suggestions");
        window.find("exe-output-suggestion-0");
        assert!(
            window.try_find("exe-output-suggestion-1").is_none(),
            "只显示匹配的模组（LowMod）"
        );
        window.click("exe-output-suggestion-0", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("exe-output-suggestions").is_none(),
            "点选某个模组后菜单应收起"
        );
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
    });
}

#[gpui_kit::test]
fn panel_split_and_column_resize_handles_drag_within_bounds(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let ratio0 = view.read(cx).left_ratio();
        let left0 = window.find("left-panel-shell").bounds().size.width;
        let right0 = window.find("right-panel-shell").bounds().size.width;
        let split0 = window.find("panel-split").bounds().origin.x;
        // 拖拽条 #panel-split 向右拖到右侧面板最右页签（左面板变宽、右面板变窄）
        window.drag_to("panel-split", "tab-launch-diag", cx);
        window.render_frame(cx);
        let ratio1 = view.read(cx).left_ratio();
        assert_ne!(ratio1, ratio0, "面板分隔条应改变左侧占比");
        assert!((0.18..=0.82).contains(&ratio1), "占比应限制在软范围：{ratio1}");
        let left1 = window.find("left-panel-shell").bounds().size.width;
        let right1 = window.find("right-panel-shell").bounds().size.width;
        let split1 = window.find("panel-split").bounds().origin.x;
        assert!(left1 > left0 + px(100.), "左侧面板实际宽度应随占比变大：{left0:?} → {left1:?}");
        assert!(right1 < right0 - px(100.), "右侧面板实际宽度应相应变小：{right0:?} → {right1:?}");
        assert!(split1 > split0 + px(100.), "分隔条应随左面板边缘移动：{split0:?} → {split1:?}");

        let cols0 = view.read(cx).mod_col_widths_for_test();
        let sum0: f32 = cols0.iter().sum();
        window.drag_to("col-resize-0", "tab-launch-diag", cx);
        window.render_frame(cx);
        let cols1 = view.read(cx).mod_col_widths_for_test();
        assert!(cols1[0] > cols0[0], "名称列应被拖宽：{cols0:?} → {cols1:?}");
        assert!((140.0..=420.0).contains(&cols1[0]), "列宽应限制在软范围：{}", cols1[0]);
        for i in 1..4 {
            assert!(
                cols1[i] < cols0[i],
                "拖 1|2 时后面第 {} 列都应按比例联动补偿：{cols0:?} → {cols1:?}",
                i + 1
            );
        }
        let sum1: f32 = cols1.iter().sum();
        assert!((sum1 - sum0).abs() < 0.5, "拖拽列宽不改变总宽：{sum0} → {sum1}");
        // 反方向拖动：向左拖只会让边界向左，绝不能反而把列推向右。
        window.drag_to("col-resize-0", "profile-dropdown", cx);
        window.render_frame(cx);
        let cols2 = view.read(cx).mod_col_widths_for_test();
        assert!(cols2[0] < cols1[0], "向左拖动名称列边界应向左移动：{cols1:?} → {cols2:?}");
        for i in 1..4 {
            assert!(
                cols2[i] > cols1[i],
                "向左拖时后面第 {} 列都应一起变宽：{cols1:?} → {cols2:?}",
                i + 1
            );
        }
        let sum2: f32 = cols2.iter().sum();
        assert!((sum2 - sum1).abs() < 0.5, "总宽保持不变：{sum1} → {sum2}");
        assert!(!view.read(cx).status_is_error());
    });
}

#[gpui_kit::test]
fn plugin_columns_drag_scrollbars_auto_hide_and_info_panel(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);

        // 右侧插件表列宽可拖拽，且方向与指针一致、相邻列反向补偿。
        let p0 = view.read(cx).plugin_col_widths_for_test();
        window.drag_to("plugin-col-resize-0", "tab-plugins", cx);
        window.render_frame(cx);
        let p1 = view.read(cx).plugin_col_widths_for_test();
        assert!(p1[0] < p0[0], "向左拖动插件名称列边界应向左移动：{p0:?} → {p1:?}");
        for i in 1..4 {
            assert!(p1[i] > p0[i], "插件后续第 {} 列应一起补偿：{p0:?} → {p1:?}", i + 1);
        }
        let psum0: f32 = p0.iter().sum();
        let psum1: f32 = p1.iter().sum();
        assert!((psum1 - psum0).abs() < 0.5, "插件列总宽保持不变：{psum0} → {psum1}");
        window.drag_to("plugin-col-resize-0", "tab-launch-diag", cx);
        window.render_frame(cx);
        let p2 = view.read(cx).plugin_col_widths_for_test();
        assert!(p2[0] > p1[0], "向右拖动插件名称列边界应向右移动：{p1:?} → {p2:?}");
        for i in 1..4 {
            assert!(p2[i] < p1[i], "插件后续第 {} 列应一起供出空间：{p1:?} → {p2:?}", i + 1);
        }
        let psum2: f32 = p2.iter().sum();
        assert!((psum2 - psum1).abs() < 0.5, "插件列总宽保持不变：{psum1} → {psum2}");

        // 两个列表的自绘滚动条：平时隐藏，鼠标移到右缘热区才展开，离开后自动收起；
        // 每次展开/收拢目标切换都会推进动画代数，驱动滑出/收拢动效。
        assert_eq!(view.read(cx).scrollbar_anim_generation(true), 0);
        assert_eq!(view.read(cx).scrollbar_anim_generation(false), 0);
        assert!(!view.read(cx).scrollbar_expanded(true), "模组滚动条默认隐藏");
        assert!(!view.read(cx).scrollbar_expanded(false), "插件滚动条默认隐藏");
        window.hover("mods-scroll-track", cx);
        window.render_frame(cx);
        assert!(view.read(cx).scrollbar_expanded(true), "鼠标移到模组列表右缘应展开滚动条");
        assert_eq!(view.read(cx).scrollbar_anim_generation(true), 1, "展开应触发一次滑出动效");
        assert!(!view.read(cx).scrollbar_expanded(false), "插件滚动条不受模组列表悬停影响");
        window.hover("plugins-scroll-track", cx);
        window.render_frame(cx);
        assert!(view.read(cx).scrollbar_expanded(false), "鼠标移到插件列表右缘应展开滚动条");
        assert_eq!(view.read(cx).scrollbar_anim_generation(false), 1);
        assert_eq!(view.read(cx).scrollbar_anim_generation(true), 2, "离开模组列表后触发收拢动效");
        assert!(!view.read(cx).scrollbar_expanded(true), "离开模组列表右缘后自动隐藏");
        window.hover("plugin-row-HighMod.esp", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).scrollbar_expanded(false), "离开插件列表右缘后自动隐藏");
        assert_eq!(view.read(cx).scrollbar_anim_generation(false), 2, "离开插件列表后触发收拢动效");

        // 右侧封装包 / 数据区域也提供同款侧边滚动条：默认收拢，悬停右缘展开。
        window.click("tab-packages", cx);
        window.render_frame(cx);
        window.find("packages-scroll-track");
        window.find("packages-scroll-thumb");
        assert!(!view.read(cx).aux_scrollbar_expanded_for_test(true));
        window.hover("packages-scroll-track", cx);
        window.render_frame(cx);
        assert!(view.read(cx).aux_scrollbar_expanded_for_test(true));
        assert_eq!(view.read(cx).aux_scrollbar_anim_generation_for_test(true), 1);
        window.click("tab-data", cx);
        window.render_frame(cx);
        window.find("data-scroll-track");
        window.find("data-scroll-thumb");
        assert!(!view.read(cx).aux_scrollbar_expanded_for_test(false));
        window.hover("data-scroll-track", cx);
        window.render_frame(cx);
        assert!(view.read(cx).aux_scrollbar_expanded_for_test(false));
        assert_eq!(view.read(cx).aux_scrollbar_anim_generation_for_test(false), 1);

        // 左下角信息面板：显示运行信息（冲突警告 / 启动速度 / 扫描耗时 / N 网链接 / Agent / 运行阶段）
        for id in [
            "info-warnings",
            "info-startup",
            "info-scan-rate",
            "info-nexus",
            "info-agent",
            "info-phase",
        ] {
            window.find(id);
        }
        let warnings = window.find("info-warnings").label().unwrap_or_default().to_owned();
        assert!(warnings.contains("冲突警告"), "{warnings}");
        let scan = window.find("info-scan-rate").label().unwrap_or_default().to_owned();
        assert!(scan.contains("扫描耗时"), "{scan}");
        let agent = window.find("info-agent").label().unwrap_or_default().to_owned();
        assert!(agent.contains("Agent") && agent.contains("状态：未启用"), "{agent}");
        // 版本列：与 meta.ini 的 newestVersion 对比（最新 = 1.0，不显示箭头；落后 = 1.0 → 2.0）
        let latest_version = window
            .find("mod-version-HighMod")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert_eq!(latest_version, "1.0");
        let outdated_version = window
            .find("mod-version-DisabledMod")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert_eq!(outdated_version, "1.0 → 2.0");
        // “人工智能”按钮：打开外部 Agent 选择弹窗，提供通用接入与外部软件列表。
        window.click("sb-agent", cx);
        window.render_frame(cx);
        window.find("agent-choice-generic");
        window.find("agent-choice-app-doubao");
        window.find("agent-rescan");
        // 通用接入：不绑定任何特定软件，只生成并复制标准提示词。
        window.click("agent-choice-generic", cx);
        window.render_frame(cx);
        assert!(root.join("cache/agent_connect_prompt.txt").is_file());
        assert!(root.join("cache/agent_bridge.json").is_file());
        let generic_cfg = fs::read_to_string(root.join("cache/agent_link.json")).unwrap_or_default();
        assert!(
            generic_cfg.contains("\"agent_id\":\"generic\"")
                && generic_cfg.contains("\"launch\":\"clipboard\""),
            "{generic_cfg}"
        );
        let generic_clip = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let generic_prompt = fs::read_to_string(root.join("cache/agent_connect_prompt.txt")).unwrap();
        assert!(
            generic_clip.contains("\"op\":\"hello\"")
                && generic_clip.contains("127.0.0.1:")
                && generic_clip == generic_prompt,
            "通用接入应把完整标准提示词复制到剪贴板：{generic_clip}"
        );
        // 应用型 Agent 的接入配置生成由 mossc-app 测试覆盖（不实际拉起外部程序，避免误触安全防护）。
        assert!(matches!(
            view.read(cx).state().unwrap().agent_link_status,
            mossc_app::AgentLinkStatus::Waiting
        ));
        let nexus = window.find("info-nexus").label().unwrap_or_default().to_owned();
        assert!(nexus.contains("账号：—"), "{nexus}");
        assert!(nexus.contains("状态：未配置 API Key"), "{nexus}");
        let mut st = view.read(cx).state().unwrap().clone();
        st.nexus_api_key_configured = true;
        st.nexus_link_status = mossc_app::NexusLinkStatus::Ok;
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(mossc_app::AppEvent::StateUpdated(std::sync::Arc::new(st.clone())), window, cx)
        });
        window.render_frame(cx);
        let nexus = window.find("info-nexus").label().unwrap_or_default().to_owned();
        assert!(nexus.contains("状态：链接成功"), "{nexus}");
        assert!(!nexus.contains("网速"), "{nexus}");
        // 正在下载时，左侧 N 网信息面板也不再展示网速（下载速度仅在下载页任务行展示）。
        st.download_tasks = vec![
            mossc_app::DownloadTaskData {
                id: 1,
                mod_id: 10,
                file_id: 20,
                mod_name: "高清地图纹理".into(),
                file_name: "HighResMap.zip".into(),
                version: None,
                phase: mossc_app::DownloadPhase::Downloading,
                downloaded: 10 * 1024 * 1024,
                total: 100 * 1024 * 1024,
                speed_bps: 2 * 1024 * 1024,
                connections: 6,
                link_count: 1,
                error: None,
                done: false,
                succeeded: false,
            },
            mossc_app::DownloadTaskData {
                id: 2,
                mod_id: 11,
                file_id: 21,
                mod_name: "小型补丁".into(),
                file_name: "SmallPatch.zip".into(),
                version: None,
                phase: mossc_app::DownloadPhase::Downloading,
                downloaded: 1024,
                total: 4096,
                speed_bps: 512 * 1024,
                connections: 1,
                link_count: 1,
                error: None,
                done: false,
                succeeded: false,
            },
        ];
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(mossc_app::AppEvent::StateUpdated(std::sync::Arc::new(st)), window, cx)
        });
        window.render_frame(cx);
        let nexus = window.find("info-nexus").label().unwrap_or_default().to_owned();
        assert!(!nexus.contains("网速"), "{nexus}");
        assert!(view.read(cx).startup_ms() >= 0.0);
        assert!(!view.read(cx).status_is_error());
    });
}

#[gpui_kit::test]
fn drag_mod_row_reorders_and_writes_modlist(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let modlist_path = root.join("profiles/UK/modlist.txt");
    let list_before = fs::read_to_string(&modlist_path).unwrap();
    let (window, view) = open_mossc_window(cx, root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let before_order: Vec<String> = view
            .read(cx)
            .state()
            .unwrap()
            .mods
            .iter()
            .map(|m| m.name.clone())
            .collect();
        assert_eq!(
            before_order,
            vec![
                "DLC: Dawnguard.esm",
                "ExtraMod",
                "分组_separator",
                "DisabledMod",
                "LowMod",
                "HighMod",
                "Overwrite",
            ],
            "左边列表应按优先级升序（1..N）显示，Overwrite 固定最后"
        );

        // 拖 LowMod 到 HighMod：原生指针事件经过根 on_mouse_up → MoveMod → modlist.txt
        window.drag_to("mod-row-LowMod", "mod-row-HighMod", cx);
        window.render_frame(cx);
        let v = view.read(cx);
        assert!(!v.status_is_error(), "拖拽不应报错：{}", v.status_text());
        let after_order: Vec<String> = v
            .state()
            .unwrap()
            .mods
            .iter()
            .map(|m| m.name.clone())
            .collect();
        assert_ne!(before_order, after_order, "拖拽后行顺序应变化");
        let list_after = fs::read_to_string(&modlist_path).unwrap();
        assert_ne!(list_before, list_after, "拖拽成功后应写回 modlist.txt");
        assert!(root.join("profiles/UK/modlist.txt.autosave").exists(), "写盘前应生成 .autosave 备份");
        assert_eq!(list_after.lines().count(), list_before.lines().count(), "仅调整顺序，不增删行");
    });
}

#[gpui_kit::test]
fn drag_mod_onto_separator_moves_into_group_sorted(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let modlist_path = root.join("profiles/UK/modlist.txt");
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // 拖到分组符行：应按“移入分组”处理，而不是提示目标不可排序。
        window.drag_to("mod-row-ExtraMod", "mod-row-分组_separator", cx);
        window.render_frame(cx);
        let v = view.read(cx);
        assert!(
            !v.status_is_error(),
            "拖到分组符不应报错：{}",
            v.status_text()
        );
        let names: Vec<String> = v
            .state()
            .unwrap()
            .mods
            .iter()
            .map(|m| m.name.clone())
            .collect();
        let sep_pos = names
            .iter()
            .position(|n| n == "分组_separator")
            .expect("分组符应保留在列表");
        assert_eq!(
            &names[sep_pos + 1..sep_pos + 5],
            &["DisabledMod", "ExtraMod", "HighMod", "LowMod"],
            "拖入分组后应按名称正常排序：{names:?}"
        );
        let modlist = fs::read_to_string(&modlist_path).unwrap();
        assert_eq!(
            modlist.matches("ExtraMod").count(),
            1,
            "拖入分组不得复制条目：{modlist}"
        );
    });
}

#[gpui_kit::test]
fn running_phase_locks_ui_pauses_render_and_recovers(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.find("mod-row-HighMod");

        view.update(cx, |v, cx| v.simulate_running_for_test(4321, "SKSE", cx));
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert!(v.is_ui_paused(), "Running 阶段 UI 应暂停");
        }
        let lock = window.find("running-lock");
        assert_eq!(lock.role(), Some(Role::Status));
        assert!(lock.label().unwrap_or("").contains("游戏运行中"));
        assert!(window.try_find("mossc-root").is_none(), "Running 阶段不应渲染主界面树");
        assert!(window.try_find("mod-row-HighMod").is_none(), "Running 阶段不应渲染列表");
        assert!(window.try_find("plugins-virtual").is_none(), "Running 阶段不应渲染插件虚拟列表");

        view.update(cx, |v, cx| v.simulate_editing_for_test(cx));
        window.render_frame(cx);
        assert!(!view.read(cx).is_ui_paused());
        window.find("mossc-root");
        window.find("mod-row-HighMod");
        window.find("plugin-row-HighMod.esp");
    });
}

#[gpui_kit::test]
fn mod_toolbar_more_menu_summary_hover_and_order_backup(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let modlist_path = root.join("profiles/UK/modlist.txt");
    let loadorder_path = root.join("profiles/UK/loadorder.txt");
    let mods_dir = root.join("Mod/mods");
    let modlist_before = fs::read(&modlist_path).unwrap();
    let loadorder_before = fs::read(&loadorder_path).unwrap();
    let mut mods_entries_before: Vec<String> = fs::read_dir(&mods_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    mods_entries_before.sort();
    let (window, view) = open_mossc_window(cx, root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // 左侧顶部新工具行
        for id in [
            "btn-mod-more",
            "btn-mod-backup",
            "btn-mod-restore",
            "mod-active-summary",
        ] {
            window.find(id);
        }
        {
            let v = view.read(cx);
            let s = v.mod_summary();
            assert_eq!((s.enabled, s.mods), (2, 4));
            assert_eq!((s.unmanaged, s.separators, s.backups), (1, 1, 0));
        }
        // 悬浮已激活统计 → 显示明细浮层（仅“全部”一列，不再有“可见的”列）
        window.hover("mod-active-summary", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).hover_summary(), SummaryHover::Mods);
        window.find("summary-popup-mods");
        assert_eq!(
            window.find("active-mod-count").label().as_deref(),
            Some("2")
        );

        // 三点菜单：展示完整功能项
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        for id in [
            "mod-more-create-mod",
            "mod-more-create-separator",
            "mod-more-enable-all",
            "mod-more-disable-all",
            "mod-more-collapse-all",
            "mod-more-expand-all",
            "mod-more-backup",
            "mod-more-restore",
        ] {
            window.find(id);
        }

        // 创建新模组 → 居中弹出新建模组对话框；取消不写 mods 目录与 modlist
        window.click("mod-more-create-mod", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::NewMod)));
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert!(view.read(cx).open_dropdown_kind().is_none());
        let mut mods_entries_after: Vec<String> = fs::read_dir(&mods_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        mods_entries_after.sort();
        assert_eq!(mods_entries_after, mods_entries_before);
        assert_eq!(fs::read(&modlist_path).unwrap(), modlist_before);

        // 折叠 / 展开全部分组符（仅会话态，不写盘）
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-collapse-all", cx);
        window.render_frame(cx);
        assert!(view
            .read(cx)
            .state()
            .unwrap()
            .mods
            .iter()
            .filter(|m| m.kind.is_separator())
            .all(|m| m.collapsed));
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-expand-all", cx);
        window.render_frame(cx);
        assert!(view
            .read(cx)
            .state()
            .unwrap()
            .mods
            .iter()
            .filter(|m| m.kind.is_separator())
            .all(|m| !m.collapsed));
        assert_eq!(fs::read(&modlist_path).unwrap(), modlist_before);

        // 启用所有 → 仅普通模组被启用；还原排序备份回到初始内容
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-enable-all", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).state().unwrap().mod_active_count, 4);
        assert_eq!(
            window.find("active-mod-count").label().as_deref(),
            Some("4")
        );
        window.click("btn-mod-backup", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).state().unwrap().mod_order_backup_count,
            1
        );
        let backup_dir = root.join("profiles/UK/order_backups/mods");
        let backups: Vec<PathBuf> = fs::read_dir(&backup_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0]).unwrap(), fs::read(&modlist_path).unwrap());

        // 禁用所有 → 0
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-disable-all", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).state().unwrap().mod_active_count, 0);
        // 点击还原 → 弹出备份选择框 → 选择一份备份（启用全部后的状态 → 4 个）
        window.click("btn-mod-restore", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::OrderBackupPicker)
        ));
        window.click("order-backup-0", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).state().unwrap().mod_active_count, 4);
        assert!(view.read(cx).status_text().contains("还原"));
        assert!(!view.read(cx).status_is_error(), "{}", view.read(cx).status_text());

        // 右侧插件工具行：悬浮明细 + 排序备份/还原
        window.find("btn-plugin-backup");
        window.find("btn-plugin-restore");
        window.find("plugin-active-summary");
        {
            let s = view.read(cx).plugin_summary();
            assert_eq!((s.active, s.total), (6, 6));
            assert_eq!((s.esm_active, s.esm), (5, 5));
            assert_eq!((s.esp_active, s.esp), (1, 1));
            assert_eq!((s.esh, s.esl), (0, 0));
        }
        window.hover("plugin-active-summary", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).hover_summary(), SummaryHover::Plugins);
        window.find("summary-popup-plugins");
        window.click("btn-plugin-backup", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).state().unwrap().plugin_order_backup_count,
            1
        );
        let plugin_backup_dir = root.join("profiles/UK/order_backups/plugins");
        let plugin_backups: Vec<PathBuf> = fs::read_dir(&plugin_backup_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(plugin_backups.len(), 1);
        assert_eq!(fs::read(&plugin_backups[0]).unwrap(), loadorder_before);
        window.click("btn-plugin-restore", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::OrderBackupPicker)
        ));
        window.click("order-backup-0", cx);
        window.render_frame(cx);
        assert_eq!(fs::read(&loadorder_path).unwrap(), loadorder_before);
        assert!(view.read(cx).status_text().contains("插件排序备份"));
    });
}

#[gpui_kit::test]
fn new_mod_dialog_creates_empty_mod_after_confirm(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let modlist_path = root.join("profiles/UK/modlist.txt");
    let (window, view) = open_mossc_window(cx, root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        window.click("mod-more-create-mod", cx);
        window.render_frame(cx);
        assert!(matches!(view.read(cx).active_dialog(), Some(ActiveDialog::NewMod)));
        window.click("mod-name-input", cx);
        window.input("MyNewMod", cx);
        window.click("ok", cx);
        window.render_frame(cx);
        {
            let v = view.read(cx);
            assert!(v.active_dialog().is_none());
            assert!(!v.status_is_error(), "{}", v.status_text());
            assert!(v.state().unwrap().mods.iter().any(|m| m.name == "MyNewMod" && m.active));
            let mods = &v.state().unwrap().mods;
            assert_eq!(mods.last().map(|m| m.name.as_str()), Some("Overwrite"));
            assert_eq!(mods[mods.len() - 2].name, "MyNewMod", "新建模组应排在最下方、Overwrite 之前");
        }
        assert!(root.join("Mod/mods/MyNewMod").is_dir());
        assert!(fs::read_to_string(&modlist_path).unwrap().contains("+MyNewMod"));
    });
}

#[gpui_kit::test]
fn startup_collapses_separator_groups_and_uses_custom_window_controls(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window_raw(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("mod-row-分组_separator").is_some(),
            "折叠的分组符本身仍显示"
        );
        assert!(
            window.try_find("mod-row-HighMod").is_none(),
            "启动时模组列表默认折叠分组符分组"
        );
        assert!(window.try_find("btn-run").is_some(), "启动按钮位于可执行程序下拉框上方");
        assert!(window.try_find("btn-edit-exe").is_some(), "可执行程序配置入口移入下方工具列表");
        assert!(window.try_find("minimize").is_some());
        assert!(window.try_find("maximize").is_some());
        assert!(window.try_find("close").is_some());
        assert_eq!(window.find("mossc-status").label().unwrap_or(""), "就绪：profile UK");

        // 点击折叠分组符后展开，被折叠的模组重新出现
        window.click("sep-fold-分组_separator", cx);
        window.render_frame(cx);
        assert!(window.try_find("mod-row-HighMod").is_some());
        let st = view.read(cx).state().unwrap();
        assert!(st.mods.iter().any(|m| m.name == "HighMod"));
    });
}

#[gpui_kit::test]
fn plugin_group_filter_works(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    write(&root.join("Mod/mods/LowMod/A.esp"), &tes4(0));
    write(&root.join("Mod/mods/HighMod/Z.esp"), &tes4(0));
    write(&root.join("game/Data/Game.esp"), &tes4(0));
    write(
        &root.join("profiles/UK/plugins.txt"),
        "*HighMod.esp\n*A.esp\n*Z.esp\n*Game.esp\n",
    );
    let loadorder_path = root.join("profiles/UK/loadorder.txt");
    write(
        &loadorder_path,
        "# loadorder\nSkyrim.esm\nUpdate.esm\nDawnguard.esm\nHearthFires.esm\nDragonborn.esm\nZ.esp\nHighMod.esp\nA.esp\nGame.esp\n",
    );
    let (window, view) = open_mossc_window(cx, root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for name in ["Game.esp", "HighMod.esp", "A.esp", "Z.esp"] {
            let id = ElementId::Name(format!("plugin-row-{name}").into());
            assert!(
                window.try_find(id).is_some(),
                "初始应显示插件 {name}"
            );
        }

        // 插件工具栏已移除独立“排序”按钮（改用左侧可执行程序启动 LOOT）
        assert!(window.try_find("plugin-sort").is_none(), "不应再渲染独立排序按钮");

        // 分组筛选：来自模组的插件（隐藏游戏本体 Game.esp）
        window.click("plugin-group-dropdown", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::PluginGroup));
        window.find("dropdown-panel-plugin-group");
        window.click("dropdown-plugin-group-from-mods", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).plugin_group(), PluginGroup::FromMods);
        {
            let v = view.read(cx);
            assert!(v.open_dropdown_kind().is_none());
            assert!(v.status_text().contains("来自模组"), "{}", v.status_text());
        }
        assert!(window.try_find("plugin-row-Game.esp").is_none(), "游戏本体插件应被分组筛选隐藏");
        for name in ["A.esp", "HighMod.esp", "Z.esp"] {
            let id = ElementId::Name(format!("plugin-row-{name}").into());
            assert!(
                window.try_find(id).is_some(),
                "来自模组的插件 {name} 应保持可见"
            );
        }
        assert!(
            window
                .find("plugin-group-dropdown")
                .label()
                .unwrap_or("")
                .contains("来自模组")
        );

        // 分组筛选下禁用拖拽排序（保留点击选择）
        let before = fs::read(&loadorder_path).unwrap();
        view.update(cx, |v, cx| v.begin_plugin_drag_for_test("A.esp", 100., cx));
        assert!(view.read(cx).status_text().contains("分组筛选时已禁用拖拽排序"));
        assert_eq!(fs::read(&loadorder_path).unwrap(), before);

        // 切回全部分组：Game.esp 重新出现
        window.click("plugin-group-dropdown", cx);
        window.render_frame(cx);
        window.click("dropdown-plugin-group-all", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).plugin_group(), PluginGroup::All);
        assert!(window.try_find("plugin-row-Game.esp").is_some());
        window.find("plugin-group-dropdown");
    });
}

#[gpui_kit::test]
fn theme_and_language_dropdowns_and_separator_group_filters_left_list(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // 模组与插件列表工具栏不再保留冗余刷新按钮，右侧已激活统计完整落在右栏内。
        assert!(window.try_find("config-refresh").is_none());
        assert!(window.try_find("plugin-refresh").is_none());
        let shell = window.find("right-panel-shell").bounds();
        let stat = window.find("plugin-active-summary").bounds();
        assert!(
            stat.origin.x >= shell.origin.x
                && stat.origin.x + stat.size.width <= shell.origin.x + shell.size.width + px(1.),
            "已激活统计应完整显示在右侧面板内：shell={shell:?} stat={stat:?}"
        );

        // 顶栏主题按钮直接展开主题选择菜单，不打开设置弹窗首页；未选择前主题不变。
        assert_eq!(view.read(cx).state().unwrap().theme, "blue");
        window.click("tb-theme", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        window.find("dropdown-panel-theme");
        window.find("theme-select-blue");
        window.find("theme-select-purple");
        window.find("theme-select-red");
        window.find("theme-select-green");
        window.find("theme-select-dark");
        // 点击当前主题（蓝色）仅关闭菜单，不改变主题。
        window.click("theme-select-blue", cx);
        window.render_frame(cx);
        assert!(window.try_find("dropdown-panel-theme").is_none());
        assert_eq!(view.read(cx).state().unwrap().theme, "blue");
        // 顶栏语言按钮同样直接展开语言选择菜单（不进入设置弹窗），格式与主题菜单一致。
        window.click("tb-language", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        window.find("dropdown-panel-language");
        window.find("language-select-auto");
        window.click("language-select-auto", cx);
        window.render_frame(cx);
        assert!(window.try_find("dropdown-panel-language").is_none());
        assert_eq!(view.read(cx).state().unwrap().language, "zh-CN");
        // 顶栏“设置”按钮打开设置面板（主题与语言为下拉框），未保存前不改变设置。
        window.click("tb-settings", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::Settings)
        ));
        window.find("settings-panel");
        // 左侧栏目标题已简化改名。
        assert_eq!(window.find("settings-nav-modlist").label(), Some("列表"));
        assert_eq!(window.find("settings-nav-nexus").label(), Some("Nexus"));
        assert_eq!(window.find("settings-nav-workarounds").label(), Some("策略"));
        assert_eq!(window.find("settings-nav-advanced").label(), Some("实例"));
        // 常规页：语言下拉 + 下载列表行为开关
        window.find("settings-language-select");
        window.find("settings-toggle-download-details");
        window.find("settings-toggle-compact-downloads");
        window.click("settings-toggle-download-details", cx);
        window.render_frame(cx);
        // 主题页：主题下拉 + 恢复默认浅色按钮
        window.click("settings-nav-appearance", cx);
        window.render_frame(cx);
        window.find("settings-theme-select");
        window.find("settings-reset-theme");
        // 模组列表页
        window.click("settings-nav-modlist", cx);
        window.render_frame(cx);
        window.find("settings-toggle-collapse-on-start");
        window.find("settings-toggle-show-unmanaged");
        // 路径页
        window.click("settings-nav-paths", cx);
        window.render_frame(cx);
        window.find("settings-panel");
        window.click("settings-nav-nexus", cx);
        window.render_frame(cx);
        window.find("settings-nexus-oneclick");
        window.click("settings-nav-plugins", cx);
        window.render_frame(cx);
        window.find("settings-toggle-dirty-flags");
        window.click("settings-nav-workarounds", cx);
        window.render_frame(cx);
        window.find("settings-reset-layout");
        window.click("settings-nav-diagnostics", cx);
        window.render_frame(cx);
        window.find("settings-panel");
        // 弹窗三层结构：标题栏 / 可滚动内容区 / 固定页脚。
        window.find("dialog-header");
        window.find("dialog-body");
        window.find("dialog-footer");
        // 诊断包卡片：导出与打开诊断目录按钮；可分享模组清单导出按钮。
        window.find("settings-export-diagnostics");
        window.find("settings-open-diagnostics-dir");
        window.find("settings-export-modlist");
        window.click("settings-nav-advanced", cx);
        window.render_frame(cx);
        window.find("settings-panel");
        // 从 MO2 迁移导入按钮与彻底迁移选项。
        window.find("settings-import-mo2");
        window.find("settings-mo2-thorough");
        window.click("settings-nav-general", cx);
        window.render_frame(cx);
        window.find("settings-language-select");

        // 对话框标题栏可拖拽：拖动后偏移发生变化，取消后下一次打开会重新居中。
        window.drag_to("dialog-drag-handle", "tab-launch-diag", cx);
        window.render_frame(cx);
        let offset = view.read(cx).dialog_offset();
        assert!(
            offset.0.abs() > 1.0 || offset.1.abs() > 1.0,
            "拖动对话框标题栏应产生位移，offset={offset:?}"
        );

        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert_eq!(view.read(cx).state().unwrap().theme, "blue");
        window.click("tb-settings", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::Settings)
        ));
        assert_eq!(view.read(cx).dialog_offset(), (0., 0.), "重新打开弹窗应回到居中位置");
        window.find("settings-language-select");
        // 保存：保留原主题/语言，同时写入常规页的行为开关（下载元信息已关闭）。
        window.click("settings-toggle-download-details", cx);
        window.render_frame(cx);
        // 模组列表：关闭“显示非托管条目”，保存后应立即从左侧列表消失。
        window.click("settings-nav-modlist", cx);
        window.render_frame(cx);
        window.click("settings-toggle-show-unmanaged", cx);
        window.render_frame(cx);
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert!(!view.read(cx).status_is_error(), "{}", view.read(cx).status_text());
        assert_eq!(view.read(cx).state().unwrap().theme, "blue");
        assert_eq!(view.read(cx).state().unwrap().language, "zh-CN");
        assert!(!view.read(cx).state().unwrap().show_download_details);
        assert!(!view.read(cx).state().unwrap().show_unmanaged_mods);
        assert!(fs::read_to_string(f.root.join("settings.toml"))
            .unwrap()
            .contains("show_download_details = false"));
        assert!(fs::read_to_string(f.root.join("settings.toml"))
            .unwrap()
            .contains("show_unmanaged_mods = false"));
        assert!(
            window.try_find("mod-row-DLC: Dawnguard.esm").is_none(),
            "关闭显示非托管条目后，游戏本体/DLC 行应被过滤"
        );

        // 左侧分组下拉：以 modlist 中的分组符为分组，显示该分组符及其下方模组。
        window.click("btn-unmanaged-group", cx);
        window.render_frame(cx);
        window.find("dropdown-group-分组_separator");
        assert!(window.try_find("dropdown-group-a03").is_none(), "分组不再按名称前缀生成");
        window.click("dropdown-group-分组_separator", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).visible_mod_names(),
            vec![
                "分组_separator".to_string(),
                "DisabledMod".to_string(),
                "LowMod".to_string(),
                "HighMod".to_string()
            ],
            "选择分组符分组后只显示该分组符及其下方模组"
        );
        assert!(!view.read(cx).visible_mod_names().iter().any(|n| n == "ExtraMod"));
        assert!(view.read(cx).status_text().contains("分组_separator"));

        // 切回全部模组。
        window.click("btn-unmanaged-group", cx);
        window.render_frame(cx);
        window.click("dropdown-group-none", cx);
        window.render_frame(cx);
        assert!(view.read(cx).visible_mod_names().iter().any(|n| n == "HighMod"));
        assert!(view.read(cx).visible_mod_names().iter().any(|n| n == "Overwrite"));
    });
}

#[gpui_kit::test]
fn custom_dropdowns_anchor_to_triggers_and_exe_label_is_centered(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, _view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let root = window.find("mossc-root").bounds();
        let right_edge = root.origin.x + root.size.width;
        let bottom_edge = root.origin.y + root.size.height;

        // 顶栏：配置档案下拉紧贴配置档案选择框下方，左边缘对齐且不越出窗口。
        window.click("profile-dropdown", cx);
        window.render_frame(cx);
        let trigger = window.find("profile-dropdown").bounds();
        let panel = window.find("dropdown-panel-profile").bounds();
        assert!(panel.size.width >= px(300.), "档案下拉应改为实例下拉的宽面板格式：{panel:?}");
        window.find("dropdown-profile-click-UK");
        window.find("dropdown-profile-click-Other");
        assert!((panel.origin.x - trigger.origin.x).abs() <= px(2.), "profile 下拉应与选择框左对齐：{trigger:?} vs {panel:?}");
        assert!(panel.origin.y >= trigger.origin.y + trigger.size.height - px(1.), "profile 下拉应在选择框下方：{trigger:?} vs {panel:?}");
        assert!(panel.origin.y - (trigger.origin.y + trigger.size.height) <= px(12.));
        assert!(panel.origin.x + panel.size.width <= right_edge + px(1.));
        window.click("profile-dropdown", cx);
        window.render_frame(cx);

        // 顶栏：实例下拉同样紧贴实例选择框。
        window.click("instance-dropdown", cx);
        window.render_frame(cx);
        let trigger = window.find("instance-dropdown").bounds();
        let panel = window.find("dropdown-panel-instance").bounds();
        assert!((panel.origin.x - trigger.origin.x).abs() <= px(2.), "instance 下拉应与选择框左对齐：{trigger:?} vs {panel:?}");
        assert!(panel.origin.y >= trigger.origin.y + trigger.size.height - px(1.));
        assert!(panel.origin.y - (trigger.origin.y + trigger.size.height) <= px(12.));
        assert!(panel.origin.x + panel.size.width <= right_edge + px(1.));
        window.click("instance-dropdown", cx);
        window.render_frame(cx);

        // 侧栏：可执行程序下拉紧贴选择框下方，程序名标签区域在框内水平居中。
        window.click("exe-dropdown", cx);
        window.render_frame(cx);
        let trigger = window.find("exe-dropdown").bounds();
        let panel = window.find("dropdown-panel-exe").bounds();
        assert!((panel.origin.x - trigger.origin.x).abs() <= px(2.), "可执行程序下拉应与选择框左对齐：{trigger:?} vs {panel:?}");
        assert!(panel.origin.y >= trigger.origin.y + trigger.size.height - px(1.));
        assert!(panel.origin.x + panel.size.width <= right_edge + px(1.));
        let label = window.find("exe-dropdown-label").bounds();
        let offset_x = (label.center().x - trigger.center().x).abs();
        assert!(offset_x <= px(3.), "可执行程序名称应居中：label={label:?} trigger={trigger:?}");
        window.click("exe-dropdown", cx);
        window.render_frame(cx);

        // 模组工具三点菜单：紧贴按钮下方并右对齐按钮。
        window.click("btn-mod-more", cx);
        window.render_frame(cx);
        let trigger = window.find("btn-mod-more").bounds();
        let panel = window.find("dropdown-panel-mod-more").bounds();
        assert!(panel.origin.y >= trigger.origin.y + trigger.size.height - px(1.), "三点菜单应在按钮下方：{trigger:?} vs {panel:?}");
        assert!(panel.origin.y - (trigger.origin.y + trigger.size.height) <= px(12.));
        assert!(
            ((panel.origin.x + panel.size.width) - (trigger.origin.x + trigger.size.width)).abs() <= px(2.)
                || (panel.origin.x - trigger.origin.x).abs() <= px(2.),
            "三点菜单应紧贴按钮下方并与其左/右边缘对齐：trigger={trigger:?} panel={panel:?}"
        );
        window.click("btn-mod-more", cx);
        window.render_frame(cx);

        // 模组列表底部分组筛选器：紧贴触发按钮上方弹出。
        window.click("btn-unmanaged-group", cx);
        window.render_frame(cx);
        let trigger = window.find("btn-unmanaged-group").bounds();
        let panel = window.find("dropdown-panel-unmanaged").bounds();
        assert!((panel.origin.x - trigger.origin.x).abs() <= px(2.));
        assert!(panel.origin.y + panel.size.height <= trigger.origin.y + px(1.));
        assert!(trigger.origin.y - (panel.origin.y + panel.size.height) <= px(12.));
        window.click("btn-unmanaged-group", cx);
        window.render_frame(cx);

        // 插件列表底部的分组筛选器：贴按钮上方并右对齐。
        window.click("plugin-group-dropdown", cx);
        window.render_frame(cx);
        let trigger = window.find("plugin-group-dropdown").bounds();
        let panel = window.find("dropdown-panel-plugin-group").bounds();
        assert!(panel.origin.y + panel.size.height <= trigger.origin.y + px(1.));
        assert!(trigger.origin.y - (panel.origin.y + panel.size.height) <= px(12.), "插件分组菜单应紧贴按钮上方：trigger={trigger:?} panel={panel:?}");
        assert!(((panel.origin.x + panel.size.width) - (trigger.origin.x + trigger.size.width)).abs() <= px(2.));
        window.click("plugin-group-dropdown", cx);
        window.render_frame(cx);

        // 侧栏“管理文件”：贴在按钮右侧，与按钮留有小间距并收进窗口。
        window.click("sb-manage-files", cx);
        window.render_frame(cx);
        let trigger = window.find("sb-manage-files").bounds();
        let panel = window.find("dropdown-panel-manage-files").bounds();
        assert!(panel.origin.x > trigger.origin.x + trigger.size.width);
        assert!(panel.origin.x - (trigger.origin.x + trigger.size.width) <= px(14.));
        assert!(panel.origin.x + panel.size.width <= right_edge + px(1.));
        assert!(panel.origin.y + panel.size.height <= bottom_edge + px(1.));
        window.click("sb-manage-files", cx);
        window.render_frame(cx);

        // 侧栏“警告通知”：同样贴在按钮右侧并收进窗口。
        window.click("tb-bell", cx);
        window.render_frame(cx);
        let trigger = window.find("tb-bell").bounds();
        let panel = window.find("dropdown-panel-warnings").bounds();
        assert!(panel.origin.x > trigger.origin.x + trigger.size.width);
        assert!(panel.origin.x - (trigger.origin.x + trigger.size.width) <= px(14.));
        assert!(panel.origin.x + panel.size.width <= right_edge + px(1.));
        assert!(panel.origin.y + panel.size.height <= bottom_edge + px(1.));
        window.click("tb-bell", cx);
        window.render_frame(cx);

        // 顶栏：语言下拉同样紧贴语言按钮下方。
        window.click("tb-language", cx);
        window.render_frame(cx);
        let trigger = window.find("tb-language").bounds();
        let panel = window.find("dropdown-panel-language").bounds();
        assert!(panel.origin.y >= trigger.origin.y + trigger.size.height - px(1.), "语言下拉应在按钮下方：{trigger:?} vs {panel:?}");
        assert!(panel.origin.y - (trigger.origin.y + trigger.size.height) <= px(12.));
        assert!(panel.origin.x + panel.size.width <= right_edge + px(1.));
        window.click("tb-language", cx);
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn custom_extension_controls_manual_nexus_and_plugin_button_are_rendered(
    cx: &mut TestAppContext,
) {
    cx.update(mossc_ui::init);
    let f = fixture();
    write(
        &f.root.join("themes/ocean-night.toml"),
        "format = 1\nid = \"ocean-night\"\nname = \"深海夜色\"\nbase = \"dark\"\n[colors]\nPANE = \"#0B1220\"\nACCENT_COLOR = \"#4FA3E3\"\n",
    );
    write(
        &f.root.join("languages/ja-custom.toml"),
        "format = 1\nid = \"ja-custom\"\nname = \"日本語\"\nbase = \"zh-CN\"\n[strings]\n\"设置\" = \"設定\"\n",
    );
    write(
        &f.root.join("plugins/demo-tool/plugin.toml"),
        "format = 1\nid = \"demo-tool\"\nname = \"示例工具\"\nversion = \"1.0.0\"\nruntime = \"python\"\nentry = \"main.py\"\n",
    );
    write(&f.root.join("plugins/demo-tool/main.py"), b"print('demo')\n");
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).state().unwrap().themes.len(), 1);
        assert_eq!(view.read(cx).state().unwrap().languages.len(), 1);
        assert_eq!(view.read(cx).state().unwrap().tool_plugins.len(), 1);

        // 侧栏：安装插件 / 安装主题 / 安装语言按钮 + 已安装插件按钮；下方运行信息面板仍存在。
        window.find("tb-plugin-install");
        window.find("tb-theme-install");
        window.find("tb-language-install");
        window.find("tb-plugin-run");
        // “执行插件”按钮打开插件选择菜单，菜单中列出已安装插件，并紧贴按钮右侧弹出。
        window.click("tb-plugin-run", cx);
        window.render_frame(cx);
        window.find("dropdown-panel-run-plugin");
        window.find("tool-plugin-demo-tool");
        let run_trigger = window.find("tb-plugin-run").bounds();
        let run_panel = window.find("dropdown-panel-run-plugin").bounds();
        assert!(
            run_panel.origin.x >= run_trigger.origin.x + run_trigger.size.width
                && run_panel.origin.x - (run_trigger.origin.x + run_trigger.size.width) < px(16.),
            "执行插件菜单应紧贴按钮右侧：trigger={run_trigger:?} panel={run_panel:?}"
        );
        window.click("tb-plugin-run", cx);
        window.find("info-warnings");

        // 顶栏“主题”直接展开主题菜单，包含内置主题与已安装的外部主题。
        window.click("tb-theme", cx);
        window.render_frame(cx);
        window.find("dropdown-panel-theme");
        window.find("theme-select-ocean-night");
        let theme_trigger = window.find("tb-theme").bounds();
        let theme_panel = window.find("dropdown-panel-theme").bounds();
        assert!(
            theme_panel.origin.y >= theme_trigger.origin.y + theme_trigger.size.height
                && theme_panel.origin.y - (theme_trigger.origin.y + theme_trigger.size.height) < px(16.),
            "主题菜单应紧贴主题按钮下方：trigger={theme_trigger:?} panel={theme_panel:?}"
        );
        window.click("tb-theme", cx);
        window.render_frame(cx);

        // 顶栏“语言”直接展开语言选择菜单，包含跟随系统与已安装语言包（与主题菜单同格式）。
        window.click("tb-language", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        window.find("dropdown-panel-language");
        window.find("language-select-auto");
        window.find("language-select-ja-custom");
        let lang_trigger = window.find("tb-language").bounds();
        let lang_panel = window.find("dropdown-panel-language").bounds();
        assert!(
            lang_panel.origin.y >= lang_trigger.origin.y + lang_trigger.size.height
                && lang_panel.origin.y - (lang_trigger.origin.y + lang_trigger.size.height) < px(16.),
            "语言菜单应紧贴语言按钮下方：trigger={lang_trigger:?} panel={lang_panel:?}"
        );
        window.click("language-select-auto", cx);
        window.render_frame(cx);
        assert!(window.try_find("dropdown-panel-language").is_none());

        // 设置面板：已移除主题/语言安装入口；手动 N 网用户名/API Key 输入区与一键配置并存。
        window.click("tb-settings", cx);
        window.render_frame(cx);
        window.find("settings-language-select");
        assert!(window.try_find("settings-install-language").is_none());
        window.click("settings-nav-appearance", cx);
        window.render_frame(cx);
        window.find("settings-theme-select");
        assert!(window.try_find("settings-install-theme").is_none());
        window.click("settings-nav-nexus", cx);
        window.render_frame(cx);
        window.find("settings-nexus-oneclick");
        window.find("settings-nexus-user");
        window.find("settings-nexus-key");
        window.find("settings-register-nxm");
        // 未配置时清除按钮不显示。
        assert!(window.try_find("settings-clear-nexus").is_none());
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
    });
}

#[gpui_kit::test]
fn install_button_opens_themed_in_app_explorer_picker(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("tb-install", cx);
        window.render_frame(cx);
        assert!(
            matches!(view.read(cx).active_dialog(), Some(ActiveDialog::ExplorerPicker)),
            "左侧安装模组应打开应用内资源管理器视角弹窗，实际：{:?}",
            view.read(cx).active_dialog()
        );
        // 默认起始目录存在时应有“上一级”和快捷位置；目录/文件条目真实来自磁盘。
        if window.try_find("explorer-up").is_some() {
            window.click("explorer-up", cx);
            window.render_frame(cx);
            assert!(
                matches!(view.read(cx).active_dialog(), Some(ActiveDialog::ExplorerPicker)),
                "点击上一级后仍在资源管理器弹窗"
            );
        }
        window.find("explorer-place-0");
        // 取消后关闭弹窗，不写任何真实数据。
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
    });
}

#[gpui_kit::test]
fn themed_fomod_wizard_conflict_choice_and_progress_dialogs_render(cx: &mut TestAppContext) {
    use mossc_app::{
        AppEvent, InstallGroupData, InstallMode, InstallOptionData, InstallPreviewData,
        InstallProgressData, InstallStepData,
    };
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);

        // 1. FOMOD 向导：主题化分步卡片、选项可点击区域与 上一步/下一步/安装 按钮。
        let step = |name: &str| InstallStepData {
            name: name.into(),
            groups: vec![InstallGroupData {
                name: "贴图分辨率".into(),
                rule: "SelectExactlyOne".into(),
                options: vec![
                    InstallOptionData {
                        name: "1K".into(),
                        description: "轻量版本".into(),
                        kind: "可选".into(),
                        selected: false,
                        file_count: 2,
                    },
                    InstallOptionData {
                        name: "2K".into(),
                        description: "推荐版本".into(),
                        kind: "推荐".into(),
                        selected: true,
                        file_count: 3,
                    },
                ],
            }],
        };
        let fomod = InstallPreviewData {
            archive_name: "TexturePack.zip".into(),
            install_name: "TexturePack".into(),
            conflict_with: None,
            is_folder: false,
            module_name: "Texture Pack FOMOD".into(),
            is_fomod: true,
            file_count: 5,
            summary: String::new(),
            steps: vec![step("主步骤"), step("补丁")],
        };
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(AppEvent::InstallPreview(fomod), window, cx)
        });
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::InstallPreview)
        ));
        window.find("install-option-0-0-0");
        window.find("install-option-0-0-1");
        window.find("fomod-next");
        window.click("fomod-next", cx);
        window.render_frame(cx);
        window.find("fomod-prev");
        window.find("fomod-install");
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 2. 同名模组冲突：只询问 替换 / 覆盖 / 新增。
        let conflict = InstallPreviewData {
            archive_name: "HighMod".into(),
            install_name: "HighMod".into(),
            conflict_with: Some("HighMod".into()),
            is_folder: true,
            module_name: "HighMod".into(),
            is_fomod: false,
            file_count: 2,
            summary: String::new(),
            steps: Vec::new(),
        };
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(AppEvent::InstallPreview(conflict), window, cx)
        });
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::InstallConflict)
        ));
        window.find("install-replace");
        window.find("install-merge");
        window.find("install-new");
        // 命名弹窗 1：无冲突普通安装先弹命名弹窗（默认填入安装预览推导名），取消返回。
        let plain = InstallPreviewData {
            archive_name: "PlainPack.zip".into(),
            install_name: "PlainPack".into(),
            conflict_with: None,
            is_folder: false,
            module_name: "PlainPack".into(),
            is_fomod: false,
            file_count: 1,
            summary: String::new(),
            steps: Vec::new(),
        };
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(AppEvent::InstallPreview(plain), window, cx)
        });
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::InstallName { mode: InstallMode::New })
        ));
        window.find("install-name-input");
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 命名弹窗 2：同名冲突选择“新增”也先进入命名弹窗，而不是直接开始安装。
        let conflict2 = InstallPreviewData {
            archive_name: "HighMod".into(),
            install_name: "HighMod".into(),
            conflict_with: Some("HighMod".into()),
            is_folder: true,
            module_name: "HighMod".into(),
            is_fomod: false,
            file_count: 2,
            summary: String::new(),
            steps: Vec::new(),
        };
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(AppEvent::InstallPreview(conflict2), window, cx)
        });
        window.render_frame(cx);
        window.click("install-new", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::InstallName { mode: InstallMode::New })
        ));
        window.find("install-name-input");
        window.click("cancel", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 3. 无 FOMOD 进度弹窗：只有进度条与文件计数，无底部按钮；出错自动关闭。
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(
                AppEvent::InstallProgress(InstallProgressData {
                    name: "HighMod".into(),
                    mode: InstallMode::Replace,
                    is_fomod: false,
                    stage: "复制文件".into(),
                    done: 3,
                    total: 10,
                    percent: 30.0,
                }),
                window,
                cx,
            )
        });
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::InstallProgress)
        ));
        window.find("install-progress-dialog");
        window.find("install-progress-bar");
        let detail = window
            .find("install-progress-detail")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(detail.contains("3/10") && detail.contains("30%"), "{detail}");
        assert!(window.try_find("cancel").is_none(), "进度弹窗不显示底部取消按钮");
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(
                AppEvent::Error("安装失败：演示".into()),
                window,
                cx,
            )
        });
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
    });
}

#[gpui_kit::test]
fn task_progress_dialog_shows_uninstall_and_launch_progress(cx: &mut TestAppContext) {
    use mossc_app::{AppEvent, TaskProgressData, TaskProgressKind};
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(
                AppEvent::TaskProgress(TaskProgressData {
                    kind: TaskProgressKind::Uninstall,
                    title: "正在删除模组".into(),
                    subject: "HighMod".into(),
                    badge: "卸载".into(),
                    stage: "正在移入系统回收站".into(),
                    done: 0,
                    total: 1,
                    percent: 50.0,
                }),
                window,
                cx,
            )
        });
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::TaskProgress)
        ));
        window.find("task-progress-dialog");
        window.find("task-progress-bar");
        let detail = window
            .find("task-progress-detail")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(
            detail.contains("0/1") && detail.contains("50%"),
            "{detail}"
        );
        assert!(window.try_find("cancel").is_none(), "进度弹窗不显示底部取消按钮");
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(AppEvent::TaskProgressDone, window, cx)
        });
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());

        // 启动程序进度：复用同一进度弹窗，显示当前阶段与百分比。
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(
                AppEvent::TaskProgress(TaskProgressData {
                    kind: TaskProgressKind::Launch,
                    title: "正在启动程序".into(),
                    subject: "SKSE".into(),
                    badge: "启动".into(),
                    stage: "正在建立虚拟文件系统映射".into(),
                    done: 0,
                    total: 0,
                    percent: 65.0,
                }),
                window,
                cx,
            )
        });
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::TaskProgress)
        ));
        let detail = window
            .find("task-progress-detail")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(detail.contains("65%") && detail.contains("映射"), "{detail}");
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(
                AppEvent::LaunchStarted {
                    pid: 4321,
                    title: "SKSE".into(),
                    compat: "兼容模式".into(),
                },
                window,
                cx,
            )
        });
        window.render_frame(cx);
        assert!(
            !matches!(view.read(cx).active_dialog(), Some(ActiveDialog::TaskProgress)),
            "LaunchStarted 后应关闭启动进度弹窗"
        );
    });
}

#[gpui_kit::test]
fn drag_separator_row_moves_it(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // 拖拽展开分组符行到 ExtraMod：只移动分组符这一行。
        window.drag_to("mod-row-分组_separator", "mod-row-ExtraMod", cx);
        window.render_frame(cx);
        let v = view.read(cx);
        assert!(!v.status_is_error(), "拖拽分组符不应报错：{}", v.status_text());
        let names: Vec<String> = v
            .state()
            .unwrap()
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
            ],
            "展开分组符应可拖拽移动：{names:?}"
        );
    });
}

#[gpui_kit::test]
fn downloads_page_shows_active_task_progress_speed_and_failed_task(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let (window, view) = open_mossc_window(cx, f.root.clone());
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.click("tab-downloads", cx);
        window.render_frame(cx);
        window.find("download-nxm-card");
        window.find("download-nxm-input");
        window.find("download-nxm-submit");
        assert_eq!(
            window.find("download-nxm-tip").label(),
            Some("自动下载失效时，请手动粘贴。")
        );
        let active = mossc_app::DownloadTaskData {
            id: 7,
            mod_id: 123,
            file_id: 456,
            mod_name: "高清地图纹理".into(),
            file_name: "HighResMap.zip".into(),
            version: None,
            phase: mossc_app::DownloadPhase::Downloading,
            downloaded: 25 * 1024 * 1024,
            total: 100 * 1024 * 1024,
            speed_bps: 2 * 1024 * 1024,
            connections: 6,
            link_count: 3,
            error: None,
            done: false,
            succeeded: false,
        };
        let failed = mossc_app::DownloadTaskData {
            id: 8,
            mod_id: 9,
            file_id: 10,
            mod_name: "失败示例模组".into(),
            file_name: "Broken.zip".into(),
            version: None,
            phase: mossc_app::DownloadPhase::Failed,
            downloaded: 0,
            total: 0,
            speed_bps: 0,
            connections: 1,
            link_count: 1,
            error: Some("N 网 API Key 无效或已过期（HTTP 401）".into()),
            done: true,
            succeeded: false,
        };
        view.update(cx, |v, cx| {
            v.set_download_tasks_for_test(vec![active, failed], cx);
        });
        window.render_frame(cx);
        let active_label = window.find("download-task-7").label().unwrap_or_default().to_owned();
        assert!(active_label.contains("高清地图纹理"), "{active_label}");
        assert!(active_label.contains("下载中"), "{active_label}");
        let detail = window
            .find("download-task-detail-7")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert!(detail.contains("25.0 MB / 100.0 MB"), "{detail}");
        assert!(detail.contains("2.0 MB/s"), "{detail}");
        assert!(detail.contains("6 线程 / 3 链路"), "{detail}");
        window.find("cancel-download-7");
        let failed_label = window.find("download-task-8").label().unwrap_or_default().to_owned();
        assert!(failed_label.contains("下载失败"), "{failed_label}");
        assert!(failed_label.contains("HTTP 401"), "{failed_label}");
        window.find("dismiss-download-8");
    });
}

#[gpui_kit::test]
fn window_options_target_mossc_1560x980(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let options = cx.update(|cx| mossc_ui::window_options(cx));
    let title = options.titlebar.as_ref().and_then(|t| t.title.clone());
    assert_eq!(title.as_deref(), Some("MOSSC"));
    assert!(
        options.titlebar.as_ref().is_some_and(|t| t.appears_transparent),
        "主窗口使用自绘透明标题栏"
    );
    assert!(options.app_owns_titlebar_drag, "应用接管标题栏拖拽与空白区拖动");
    let bounds = match options.window_bounds {
        Some(WindowBounds::Windowed(bounds)) => bounds,
        other => panic!("主窗口应以 Windowed 打开，实际为 {other:?}"),
    };
    assert_eq!(bounds.size.width, px(1560.));
    assert_eq!(bounds.size.height, px(980.));
}

#[gpui_kit::test]
fn warnings_bell_merges_dependency_checks_and_badge(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    // 增加一个依赖不存在 Master 的启用插件，触发“缺失 Master”检查项。
    let mods = root.join("Mod/mods");
    write(&mods.join("NeedsMod/Needs.esp"), &tes4_with_masters(0, &["Missing.esm"]));
    let uk = root.join("profiles/UK");
    let mut modlist = String::from_utf8(fs::read(uk.join("modlist.txt")).unwrap()).unwrap();
    modlist.push_str("+NeedsMod\n");
    write(&uk.join("modlist.txt"), modlist.as_bytes());
    let mut plugins = String::from_utf8(fs::read(uk.join("plugins.txt")).unwrap()).unwrap();
    plugins.push_str("*Needs.esp\n");
    write(&uk.join("plugins.txt"), plugins.as_bytes());
    let mut loadorder = String::from_utf8(fs::read(uk.join("loadorder.txt")).unwrap()).unwrap();
    loadorder.push_str("Needs.esp\n");
    write(&uk.join("loadorder.txt"), loadorder.as_bytes());

    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let (total, warnings_len) = {
            let state = view.read(cx).state().unwrap();
            (
                state.health.total_issues(),
                state.warnings.len(),
            )
        };
        let expected = total + warnings_len;
        assert!(expected >= 1);
        let expected_text = expected.to_string();
        // 模组列表顶部不再有独立的依赖检查按钮，检查结果统一合并到侧栏“警告通知”。
        assert!(window.try_find("btn-mod-checks").is_none(), "模组列表不应再有重复的检查按钮");
        assert!(window.try_find("mod-checks-badge").is_none());
        window.find("tb-bell");
        assert_eq!(
            window.find("tb-bell-badge").label().as_deref(),
            Some(expected_text.as_str()),
            "警告通知按钮应显示合并后的检查项数量角标"
        );
        // 点击侧栏警告通知按钮展开合并后的“警告通知”浮层。
        window.click("tb-bell", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Warnings));
        window.find("dropdown-panel-warnings");
        let title = window.find("warnings-title").label().unwrap_or_default().to_owned();
        assert!(
            title.contains("警告通知") && title.contains(&format!("（{expected}）")),
            "{title}"
        );
        // 缺失 Master 组排在最前（基线夹具没有前置依赖问题）。
        let item_title = window
            .find("warning-issue-0-title")
            .label()
            .unwrap_or_default()
            .to_owned();
        assert_eq!(item_title, "缺失 Master：Missing.esm");
        // 忽略第一条警告：可见计数与角标同步减一，并在底部“已忽略”区可恢复。
        window.click("warning-ignore-0", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).open_dropdown_kind(), Some(DropdownKind::Warnings));
        let after_ignore = expected - 1;
        let after_ignore_text = after_ignore.to_string();
        assert_eq!(
            window.find("tb-bell-badge").label().as_deref(),
            Some(after_ignore_text.as_str()),
            "忽略一条警告后角标应减少"
        );
        let title_ignored = window.find("warnings-title").label().unwrap_or_default().to_owned();
        assert!(
            title_ignored.contains(&format!("（{after_ignore}）")),
            "{title_ignored}"
        );
        window.find("warnings-ignored-title");
        window.find("warning-ignored-0");
        window.find("warning-restore-0");
        window.click("warning-restore-0", cx);
        window.render_frame(cx);
        let expected_text = expected.to_string();
        assert_eq!(
            window.find("tb-bell-badge").label().as_deref(),
            Some(expected_text.as_str()),
            "恢复已忽略警告后角标应恢复"
        );
        assert!(window.try_find("warnings-ignored-title").is_none());
        // 点击背景遮罩关闭浮层。
        window.click("dropdown-backdrop", cx);
        window.render_frame(cx);
        assert!(window.try_find("dropdown-panel-warnings").is_none());
        assert_eq!(view.read(cx).open_dropdown_kind(), None);
    });
}
#[gpui_kit::test]
fn profile_manager_ini_editor_roundtrip(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let ini = root.join("instance/SkyrimSE/game-config/Skyrim.ini");
    let mut original: Vec<u8> = vec![0xEF, 0xBB, 0xBF];
    original.extend_from_slice(
        b"; keep comment\r\n[General]\r\nbUseHardwareAcceleration=1\r\n[Unknown]\r\nKeepKey = keep value\r\n",
    );
    write(&root.join("profiles/UK/Skyrim.ini"), &original);
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("sb-manage", cx);
        window.render_frame(cx);
        window.find("instance-btn-ini-skyrim");
        window.click("instance-btn-ini-skyrim", cx);
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).active_dialog(),
                Some(ActiveDialog::GameIni { .. })
            ),
            "应打开 Skyrim.ini 受控编辑弹窗"
        );
        window.find("profile-ini-editor");
        // 确认保存：原样写回，BOM / CRLF / 注释 / 未识别节保持不变。
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(
            matches!(view.read(cx).active_dialog(), Some(ActiveDialog::InstanceManager)),
            "{:?}",
            view.read(cx).active_dialog()
        );
        // 关闭 INI 编辑窗应返回实例管理器，而不是直接关掉弹窗。
        window.click("instance-btn-ini-prefs", cx);
        window.render_frame(cx);
        assert!(matches!(
            view.read(cx).active_dialog(),
            Some(ActiveDialog::GameIni { .. })
        ));
        window.click("dialog-close", cx);
        window.render_frame(cx);
        assert!(
            matches!(view.read(cx).active_dialog(), Some(ActiveDialog::InstanceManager)),
            "关闭 INI 编辑窗后应回到实例管理器：{:?}",
            view.read(cx).active_dialog()
        );
        window.click("ok", cx);
        window.render_frame(cx);
        assert!(view.read(cx).active_dialog().is_none());
        assert_eq!(fs::read(&ini).unwrap(), original);
    });
}
#[gpui_kit::test]
fn topbar_history_buttons_undo_and_redo_mod_toggle(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let modlist = root.join("profiles/UK/modlist.txt");
    let (window, view) = open_mossc_window(cx, root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let before = fs::read_to_string(&modlist).unwrap();
    assert!(before.contains("+HighMod"), "{before}");

    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        // 原社交按钮位置已改为单按钮“操作历史”：重复的撤回/前进按钮已删除。
        window.find("topbar-history");
        window.find("tb-history-list");
        assert!(
            window.try_find("tb-history-undo").is_none(),
            "顶栏不应再保留与操作历史重复的撤回按钮"
        );
        assert!(
            window.try_find("tb-history-redo").is_none(),
            "顶栏不应再保留与操作历史重复的前进按钮"
        );
        // 点击 HighMod 的启用圆点 → 停用并写入操作记录。
        window.click("mod-toggle-HighMod", cx);
        window.render_frame(cx);
        assert!(fs::read_to_string(&modlist).unwrap().contains("-HighMod"));
        assert_eq!(
            view.read(cx)
                .state()
                .unwrap()
                .history_entries
                .iter()
                .rev()
                .find(|e| !matches!(e.state, mossc_app::HistoryEntryState::Undone))
                .map(|e| e.label.as_str()),
            Some("启用/停用模组")
        );
        // 操作历史列表浮层：可看到每一条记录，并通过条目按钮撤回。
        let applied_id = view
            .read(cx)
            .state()
            .unwrap()
            .history_entries
            .iter()
            .find(|e| matches!(e.state, mossc_app::HistoryEntryState::Applied))
            .map(|e| e.id)
            .expect("停用模组后应有一条已生效的操作记录");
        window.click("tb-history-list", cx);
        window.render_frame(cx);
        window.find("dropdown-panel-history");
        window.find("history-title");
        window.click(ElementId::Name(format!("history-action-{applied_id}").into()), cx);
        window.render_frame(cx);
        assert!(fs::read_to_string(&modlist).unwrap().contains("+HighMod"));
        assert!(
            view.read(cx)
                .state()
                .unwrap()
                .history_entries
                .iter()
                .any(|e| matches!(e.state, mossc_app::HistoryEntryState::Undone))
        );
        // 再次展开历史列表，对已撤回条目点击“前进”重做。
        let undone_id = view
            .read(cx)
            .state()
            .unwrap()
            .history_entries
            .iter()
            .find(|e| matches!(e.state, mossc_app::HistoryEntryState::Undone))
            .map(|e| e.id)
            .expect("撤回后应有一条已撤回的操作记录");
        window.click("tb-history-list", cx);
        window.render_frame(cx);
        window.click(ElementId::Name(format!("history-action-{undone_id}").into()), cx);
        window.render_frame(cx);
        assert!(fs::read_to_string(&modlist).unwrap().contains("-HighMod"));
        // 已移除 Ctrl+Z / Ctrl+Y 快捷键：按键不再触发撤回/重做，只由顶栏按钮控制。
        window.press("ctrl-z", cx);
        window.render_frame(cx);
        assert!(
            fs::read_to_string(&modlist).unwrap().contains("-HighMod"),
            "Ctrl+Z 不应再触发撤回操作"
        );
        window.press("ctrl-y", cx);
        window.render_frame(cx);
        assert!(
            fs::read_to_string(&modlist).unwrap().contains("-HighMod"),
            "Ctrl+Y 不应再触发重做操作"
        );
    });
}

#[gpui_kit::test]
fn double_click_mod_cells_edits_notes_version_and_name_inline(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let meta_path = root.join("Mod/mods/HighMod/meta.ini");
    // 双击备注栏：原有备注后追加内容，Enter 提交写入 meta.ini。
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.double_click("mod-notes-HighMod", cx);
        window.render_frame(cx);
        let edit = view.read(cx).inline_edit_state_for_test(cx);
        assert!(
            matches!(&edit, Some((_, "notes", _))),
            "双击备注栏应进入行内编辑：{edit:?}"
        );
        window.input("-edited", cx);
        let edit = view.read(cx).inline_edit_state_for_test(cx);
        assert!(
            edit.as_ref().is_some_and(|(_, _, v)| v == "high note-edited"),
            "输入应追加到备注输入框：{edit:?}"
        );
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            view.read(cx).inline_edit_state_for_test(cx).is_none(),
            "Enter 应提交并结束行内编辑"
        );
        let meta = fs::read_to_string(&meta_path).unwrap();
        assert!(meta.contains("notes=high note-edited"), "{meta}");
    });

    // 点击其他位置自动提交并关闭编辑（无需按 Enter）。
    let _ = cx.update_window(any, |_, window, cx| {
        window.double_click("mod-notes-HighMod", cx);
        window.render_frame(cx);
        window.input("-clickaway", cx);
        window.click("mod-row-LowMod", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            view.read(cx).inline_edit_state_for_test(cx).is_none(),
            "点击其他位置应自动结束行内编辑"
        );
        let meta = fs::read_to_string(&meta_path).unwrap();
        assert!(meta.contains("notes=high note-edited-clickaway"), "{meta}");
    });

    // 双击版本栏：追加 “2”，Enter 提交。
    let _ = cx.update_window(any, |_, window, cx| {
        window.double_click("mod-version-HighMod", cx);
        window.render_frame(cx);
        window.input("2", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        let meta = fs::read_to_string(&meta_path).unwrap();
        assert!(meta.contains("version=1.02"), "{meta}");
    });

    // 双击名称栏：全选后输入新名称并提交，目录与 modlist 同步改名。
    let _ = cx.update_window(any, |_, window, cx| {
        window.double_click("mod-name-HighMod", cx);
        window.render_frame(cx);
        window.press("ctrl-a", cx);
        window.input("RenamedMod", cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            root.join("Mod/mods/RenamedMod/meta.ini").is_file(),
            "改名后模组目录应更新"
        );
        assert!(fs::read_to_string(root.join("profiles/UK/modlist.txt"))
            .unwrap()
            .contains("+RenamedMod"));
        assert!(!view.read(cx).status_is_error(), "{}", view.read(cx).status_text());
    });
}

#[gpui_kit::test]
fn batch_selection_uses_right_click_menu_and_batch_drag_without_top_toolbar(
    cx: &mut TestAppContext,
) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root.clone());
    let any = gpui_kit::AnyWindowHandle::from(window);
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        // 顶部不再有单独的批量操作工具栏或“全部更新”按钮。
        assert!(window.try_find("mod-batch-bar").is_none());
        assert!(window.try_find("btn-batch-enable").is_none());
        assert!(window.try_find("btn-mod-update-all").is_none());
        assert!(window.try_find("btn-mod-checks").is_none());
        view.update(cx, |v, cx| {
            v.select_mod_with_modifiers_for_test("HighMod", false, false, cx);
            v.select_mod_with_modifiers_for_test("LowMod", true, false, cx);
        });
        assert_eq!(
            view.read(cx).selected_mods_for_test().len(),
            2,
            "Ctrl 点击应建立两项多选"
        );
        window.render_frame(cx);
        // 多选后拖拽其中一行到未选中的 ExtraMod：所选块整体移动到目标上方。
        window.drag_to("mod-row-LowMod", "mod-row-ExtraMod", cx);
        window.render_frame(cx);
        let names: Vec<String> = view
            .read(cx)
            .state()
            .unwrap()
            .mods
            .iter()
            .map(|m| m.name.clone())
            .collect();
        let p_low = names.iter().position(|n| n == "LowMod").unwrap();
        let p_high = names.iter().position(|n| n == "HighMod").unwrap();
        let p_extra = names.iter().position(|n| n == "ExtraMod").unwrap();
        assert_eq!((p_low as isize - p_high as isize).abs(), 1, "{names:?}");
        assert_eq!(p_low.min(p_high) + 2, p_extra, "{names:?}");
        let modlist = std::fs::read_to_string(root.join("profiles/UK/modlist.txt")).unwrap();
        let pos_extra = modlist.find("-ExtraMod").unwrap();
        let pos_high = modlist.find("+HighMod").unwrap();
        assert!(pos_extra < pos_high, "批量拖拽应写回 modlist.txt：{modlist}");
        // 多选仍在，右键所选行弹出批量操作菜单。
        window.right_click("mod-row-HighMod", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(any, |_, window, cx| {
        window.render_frame(cx);
        window.find("popup-menu");
    });
}

#[gpui_kit::test]
fn background_scan_completion_keeps_list_caches_and_uses_plugin_placeholder(cx: &mut TestAppContext) {
    cx.update(mossc_ui::init);
    let f = fixture();
    let root = f.root.clone();
    let (window, view) = open_mossc_window(cx, root);
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let base = view.read(cx).state().unwrap().clone();
        let tokens_before = view.read(cx).list_cache_tokens_for_test();

        // 模拟首次后台扫描进行中：脏插件标志尚未载入，插件 flags 列显示固定占位。
        let mut pending = base.clone();
        pending.initial_scan_pending = true;
        pending.background_jobs = 1;
        pending.show_dirty_plugin_flags = true;
        if let Some(plugin) = pending.plugins.iter_mut().find(|p| p.name == "HighMod.esp") {
            plugin.dirty = Some("ITM".into());
        }
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(mossc_app::AppEvent::StateUpdated(std::sync::Arc::new(pending.clone())), window, cx)
        });
        window.render_frame(cx);
        window.find("plugin-dirty-placeholder-HighMod.esp");

        // 扫描完成：状态中冲突统计/脏插件字段变化，但可见行集合未变，列表视图与行尺寸缓存必须复用。
        let mut done = pending;
        done.initial_scan_pending = false;
        done.background_jobs = 0;
        if let Some(m) = done.mods.iter_mut().find(|m| m.name == "HighMod") {
            m.conflict_wins = 3;
            m.conflict_loses = 1;
        }
        view.update(cx, |v, cx| {
            v.simulate_event_for_test(mossc_app::AppEvent::StateUpdated(std::sync::Arc::new(done)), window, cx)
        });
        window.render_frame(cx);
        assert!(
            window.try_find("plugin-dirty-placeholder-HighMod.esp").is_none(),
            "扫描完成后应移除插件占位"
        );
        assert_eq!(
            view.read(cx).list_cache_tokens_for_test(),
            tokens_before,
            "仅动态字段变化时不应重建模组/插件视图或行尺寸缓存"
        );
    });
    cx.run_until_parked();
}
