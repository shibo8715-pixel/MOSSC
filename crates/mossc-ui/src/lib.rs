//! MOSSC 主窗口（`mossc-ui`）—— GPUI Kit 1.x 界面层入口。
//!
//! # 分层与约束
//! - **领域数据**：`mossc_app::AppService`（唯一事实来源，负责状态、命令、持久化、VFS）；
//! - **UI 模型**：`ui_model`（纯数据：标签页、浮层、对话框、筛选视图、统计）；
//! - **布局/几何**：`layout`（尺寸常量、列宽重排、比例夹紧、滚动条几何）；
//! - **主题**：`theme`（MD3 规范 Token + 冰蓝亚克力语义色 + GPUI Kit 主题映射）；
//! - **会话状态**：`view::MosscWindow`（只保存 UI 会话状态，所有写操作发 `AppCommand`）；
//! - **渲染**：`render`（按区域拆分的 GPUI 视图，只读状态、不承载业务逻辑）。

pub mod i18n;
pub mod layout;
pub mod nxm_ipc;
pub mod render;
pub mod theme;
pub mod ui_model;
pub mod view;

pub use theme::m3;
pub use ui_model::{
    ActiveDialog, DropdownKind, MainTab, ModSummary, ModViewItem, PendingAction, PluginGroup,
    PluginSummary, RowVisual, SummaryHover,
};
pub use view::MosscWindow;
pub use layout::{WINDOW_HEIGHT, WINDOW_TITLE, WINDOW_WIDTH};

use gpui_kit::component::Theme;
use gpui_kit::*;

/// 初始化 UI 层：GPUI Kit 各层、中文区域设置、统一冰蓝亚克力组件主题与中文字体。
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    gpui_kit::component::set_locale("zh-CN");
    // 固定浅色模式；只做一次 Theme::update 写入 Token，避免重复刷新窗口。
    Theme::update(cx, theme::apply_theme);
}

/// 主窗口选项：标题 `MOSSC`，约 1560×980 并在主显示器可见区域居中，
/// 自绘透明标题栏（由应用接管标题栏拖拽与窗口按钮），带最小尺寸约束。
pub fn window_options(cx: &App) -> WindowOptions {
    // 小分辨率/高 DPI 缩放：按主显示器可用区域收缩初始窗口，不超出屏幕。
    let (w, h) = cx
        .primary_display()
        .map(|d| {
            let b = d.bounds();
            layout::initial_window_size(
                (b.size.width / px(1.)).max(0.),
                (b.size.height / px(1.)).max(0.),
            )
        })
        .unwrap_or((WINDOW_WIDTH, WINDOW_HEIGHT));
    let (min_w, min_h) = layout::min_window_size();
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(w), px(h)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(WINDOW_TITLE.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(min_w), px(min_h))),
        // Windows 11 亚克力（DWM transient acrylic）；无系统支持时回退为普通半透明/纯色。
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn phase_defaults_to_editing() {
        assert_eq!(mossc_app::Phase::default(), mossc_app::Phase::Editing);
    }

    #[test]
    fn material3_tokens_follow_google_baseline_scale() {
        assert_eq!(super::m3::PRIMARY, 0x6750A4);
        assert_eq!(super::m3::SURFACE, 0xFEF7FF);
        assert_eq!(super::m3::SHAPE_M, 12.);
        assert_eq!(super::m3::SHAPE_XL, 28.);
        assert_eq!(super::m3::TYPE_BODY_M, 14.);
        assert_eq!(super::m3::TYPE_TITLE_L, 22.);
        assert_eq!(super::theme::palette::ACCENT_COLOR(), 0x2563EB);
        // 白底主题变体：蓝色默认白底，紫/红/绿使用对应强调色，亚克力区域跟随强调色；旧值 light 兼容蓝色。
        use super::theme::{apply_theme_selection, is_dark_theme, palette};
        apply_theme_selection("purple", &[]);
        assert_eq!(palette::PANE(), 0xFFFFFF);
        assert_eq!(palette::ACCENT_COLOR(), 0x7C3AED);
        assert_eq!(palette::ACRYLIC_LEFT(), 0xE4D9FE);
        assert_eq!(palette::ACRYLIC_RIGHT(), 0xF5F0FF);
        apply_theme_selection("red", &[]);
        assert_eq!(palette::PANE(), 0xFFFFFF);
        assert_eq!(palette::ACCENT_COLOR(), 0xDC2626);
        assert_eq!(palette::ACRYLIC_LEFT(), 0xFAD4D4);
        apply_theme_selection("green", &[]);
        assert_eq!(palette::PANE(), 0xFFFFFF);
        assert_eq!(palette::ACCENT_COLOR(), 0x16A34A);
        assert_eq!(palette::ACRYLIC_RIGHT(), 0xF0FCF5);
        apply_theme_selection("light", &[]);
        assert!(!is_dark_theme());
        assert_eq!(palette::ACCENT_COLOR(), 0x2563EB);
        assert_eq!(palette::PANE(), 0xFFFFFF);
        apply_theme_selection("dark", &[]);
        assert!(is_dark_theme());
        apply_theme_selection("blue", &[]);
        assert!(!is_dark_theme());
        assert_eq!(palette::ACCENT_COLOR(), 0x2563EB);
    }
}