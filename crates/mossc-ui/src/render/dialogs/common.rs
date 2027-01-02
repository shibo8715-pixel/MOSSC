//! 对话框共用小部件与格式化工具（路径前缀裁剪、大小格式化、输入行标签、键值行）。

use super::*;

pub(super) fn trim_origin_prefix(s: &str) -> &str {
    s.trim_start_matches(|c: char| c == ' ' || c == '·')
}

/// 人类可读文件大小（与后端共用同一实现，避免前后端格式不一致）。
pub(super) use mossc_app::format_size as human_size;

impl MosscWindow {
    pub(super) fn labeled_input(label: &'static str, input: &Entity<InputState>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().font_medium().child(label))
            .child(Input::new(input).aria_label(label))
            .into_any_element()
    }

    pub(super) fn kv(k: &'static str, v: &str) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .gap_2()
            .items_start()
            .child(
                div()
                    .w(px(72.))
                    .flex_shrink_0()
                    .text_xs()
                    .font_medium()
                    .text_color(rgb(MUTED()))
                    .child(k),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(rgb(TEXT()))
                    .child(v.to_owned()),
            )
            .into_any_element()
    }
}


/// 对话框内的面板卡片：统一圆角、边框、底色与标题层级。
pub(super) fn panel_card(title: impl Into<String>, child: AnyElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(px(m3::SHAPE_M))
        .bg(glass(PANEL(), 0x80))
        .border_1()
        .border_color(glass(BORDER_SOFT(), 0x99))
        .child(
            div()
                .text_size(px(m3::TYPE_LABEL_M))
                .font_semibold()
                .text_color(rgb(ACCENT_COLOR()))
                .child(title.into()),
        )
        .child(child)
        .into_any_element()
}

/// 对话框字段下方的说明文本。
pub(super) fn field_note(text: impl Into<String>) -> AnyElement {
    div()
        .text_size(px(m3::TYPE_BODY_S))
        .text_color(rgb(MUTED()))
        .whitespace_normal()
        .child(text.into())
        .into_any_element()
}
