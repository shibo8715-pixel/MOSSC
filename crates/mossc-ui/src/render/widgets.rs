//! 共享界面动作按钮：管理面板与列表行统一使用同一套调色板语义色。
//!
//! 所有颜色都取自 `crate::theme::palette`（随浅色/深色、浅色强调色变体与外部主题包
//! 动态变化），不在按钮内写死具体色值。

use super::*;

/// 操作按钮语义风格。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActionStyle {
    Default,
    Primary,
    Danger,
}

/// 单个语义色调对应的背景/描边/前景/悬停色（`(颜色, 透明度)`）。
struct ActionTones {
    bg: (u32, u32),
    border: (u32, u32),
    fg: u32,
    hover: (u32, u32),
}

fn action_tones(style: ActionStyle) -> ActionTones {
    match style {
        ActionStyle::Primary => ActionTones {
            bg: (ACCENT_COLOR(), 0xFF),
            border: (ACCENT_COLOR(), 0xAA),
            fg: ON_PRIMARY(),
            hover: (ACCENT_HOVER(), 0xFF),
        },
        ActionStyle::Danger => ActionTones {
            bg: (DANGER_CONTAINER(), 0xAA),
            border: (DANGER(), 0xAA),
            fg: DANGER(),
            hover: (DANGER(), 0x24),
        },
        ActionStyle::Default => ActionTones {
            bg: (PANEL(), 0xAA),
            border: (BORDER_SOFT(), 0xAA),
            fg: TEXT(),
            hover: (HOVER(), 0xFF),
        },
    }
}

/// 管理面板通用操作按钮（列表右侧、表单顶部等统一尺寸与禁用态）。
pub(crate) fn action_button(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    style: ActionStyle,
    full_width: bool,
    disabled: bool,
    listener: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
) -> AnyElement {
    let label = label.into();
    let tones = action_tones(style);
    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(label.clone())
        .when(full_width, |d| d.w_full())
        .h(px(32.))
        .px(px(12.))
        .rounded(px(7.))
        .border_1()
        .border_color(glass(tones.border.0, tones.border.1))
        .bg(glass(tones.bg.0, tones.bg.1))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.5))
        .font_medium()
        .text_color(rgb(tones.fg))
        .when(!disabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(glass(tones.hover.0, tones.hover.1)))
                .on_click(listener)
        })
        .when(disabled, |d| d.opacity(0.4))
        .child(label)
        .into_any_element()
}

/// 列表行尾的紧凑胶囊操作按钮（如存档行“删除”）：与 `action_button` 共用同一套主题色，
/// 避免 `Button::danger()` 的纯色实心红在不同主题下显得生硬。
pub(crate) fn row_action_button(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    style: ActionStyle,
    disabled: bool,
    listener: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
) -> AnyElement {
    let label = label.into();
    let tones = action_tones(style);
    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(label.clone())
        .flex_none()
        .h(px(28.))
        .px(px(11.))
        .rounded(px(m3::SHAPE_FULL))
        .border_1()
        .border_color(glass(tones.border.0, tones.border.1))
        .bg(glass(tones.bg.0, tones.bg.1))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(m3::TYPE_LABEL_M))
        .font_medium()
        .text_color(rgb(tones.fg))
        .when(!disabled, |d| {
            d.cursor_pointer()
                .hover(|s| {
                    s.bg(glass(tones.hover.0, tones.hover.1))
                        .border_color(glass(tones.border.0, 0xCC))
                })
                .on_click(listener)
        })
        .when(disabled, |d| d.opacity(0.4))
        .child(label)
        .into_any_element()
}
