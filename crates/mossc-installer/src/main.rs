//! MOSSC 七页安装向导入口（`mossc-setup.exe`）。
//!
//! 同时支持无窗口自检参数 `--verify-payload`：仅检查自身尾部内嵌负载是否完整，
//! 用于打包脚本在构建后自动校验，不创建窗口、不写盘。
#![windows_subsystem = "windows"]
#![recursion_limit = "256"]

mod i18n;
mod install;
mod payload;
mod ui;

use gpui_kit::*;

fn main() {
    if std::env::args().any(|a| a == "--detect-game") {
        let found = install::detect_game_candidates();
        for c in &found {
            println!("{}\t{}", c.source, c.exe.display());
        }
        std::process::exit(if found.is_empty() { 1 } else { 0 });
    }
    if std::env::args().any(|a| a == "--verify-payload") {
        let ok = std::env::current_exe()
            .ok()
            .and_then(|p| payload::read_payload_from_file(&p).ok())
            .is_some();
        std::process::exit(if ok { 0 } else { 1 });
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            mossc_ui::init(cx);
            // 与软件本体一致：内置中文/英文，按系统语言自动选择，非中文一律英文。
            let language = if i18n::is_chinese() { "zh-CN" } else { "en-US" };
            mossc_ui::i18n::set_language(language);
            gpui_kit::component::set_locale(language);
            let dark = mossc_ui::theme::apply_theme_selection("blue", &[]);
            mossc_ui::theme::sync_gpui_theme(cx, dark);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1020.), px(800.)),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some(i18n::t("MOSSC 安装程序").into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                app_owns_titlebar_drag: true,
                window_min_size: Some(size(px(920.), px(700.))),
                window_background: WindowBackgroundAppearance::Blurred,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| ui::SetupApp::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}