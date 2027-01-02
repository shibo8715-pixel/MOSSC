//! Prefix Manager 通用小部件：按钮、勾选标签、勾选标记、页签按钮与提示行。

use gpui_kit::component::scroll::Scrollable;

use super::*;

impl PrefixApp {
    /// 各页签共用的圆角滚动列表容器。
    pub(super) fn scroll_list(
        id: &'static str,
        pad: f32,
        gap: f32,
        full_width: bool,
    ) -> Scrollable<Stateful<Div>> {
        div()
            .id(id)
            .when(full_width, |d| d.w_full())
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .rounded(px(m3::SHAPE_M))
            .border_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(PANEL(), 0xCC))
            .p(px(pad))
            .flex()
            .flex_col()
            .gap(px(gap))
    }

    pub(super) fn action_button<F>(
        &self,
        id: &'static str,
        label: &str,
        primary: bool,
        danger: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        action: F,
    ) -> AnyElement
    where
        F: Fn(&mut Self, &mut Context<Self>) + 'static,
    {
        let listener = cx.listener(move |this, _, _window, cx| {
            action(this, cx);
            cx.notify();
        });
        let mut d = div()
            .id(id)
            .h(px(32.))
            .px(px(14.))
            .rounded(px(10.))
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .text_size(px(12.5))
            .font_medium();
        if primary {
            d = d
                .bg(rgb(ACCENT_COLOR()))
                .border_color(rgb(ACCENT_COLOR()))
                .text_color(rgb(ON_PRIMARY()))
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(ACCENT_HOVER())))
                        .active(|s| s.bg(rgb(ACCENT_ACTIVE())))
                        .on_click(listener)
                });
        } else if danger {
            d = d
                .bg(rgb(DANGER_CONTAINER()))
                .border_color(rgb(DANGER()))
                .text_color(rgb(DANGER()))
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(DANGER_HOVER())).text_color(rgb(ON_PRIMARY())))
                        .active(|s| s.bg(rgb(DANGER_ACTIVE())))
                        .on_click(listener)
                });
        } else {
            d = d
                .bg(glass(PANEL(), 0xDD))
                .border_color(rgb(BORDER()))
                .text_color(rgb(TEXT()))
                .when(!disabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER())))
                        .active(|s| s.bg(rgb(SELECT_BG())))
                        .on_click(listener)
                });
        }
        if disabled {
            d = d.opacity(0.45);
        }
        d.child(label.to_owned()).into_any_element()
    }

    pub(super) fn check_chip(
        &self,
        id: &'static str,
        label: &str,
        checked: bool,
        cx: &mut Context<Self>,
        toggle: fn(&mut PrefixApp),
    ) -> AnyElement {
        let listener = cx.listener(move |this, _, _window, cx| {
            toggle(this);
            cx.notify();
        });
        div()
            .id(id)
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER())))
            .on_click(listener)
            .child(Self::check_mark(checked))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(TEXT()))
                    .child(label.to_owned()),
            )
            .into_any_element()
    }

    pub(super) fn check_mark(checked: bool) -> AnyElement {
        div()
            .size(px(16.))
            .rounded(px(4.))
            .border_1()
            .when(checked, |d| {
                d.bg(rgb(ACCENT_COLOR()))
                    .border_color(rgb(ACCENT_COLOR()))
            })
            .when(!checked, |d| {
                d.bg(glass(PANEL(), 0xE0)).border_color(rgb(OUTLINE()))
            })
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(ON_PRIMARY()))
                    .child(if checked { "✓" } else { "" }),
            )
            .into_any_element()
    }

    pub(super) fn tab_button(&self, ix: usize, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let active = self.tab == ix;
        div()
            .id(ElementId::Name(format!("pm-tab-{ix}").into()))
            .h(px(34.))
            .px(px(16.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(13.))
            .font_medium()
            .when(active, |d| {
                d.bg(rgb(ACCENT_COLOR())).text_color(rgb(ON_PRIMARY()))
            })
            .when(!active, |d| {
                d.bg(glass(PANEL(), 0xD8))
                    .text_color(rgb(MUTED()))
                    .hover(|s| s.bg(rgb(HOVER())).text_color(rgb(TEXT())))
            })
            .child(label)
            .on_click(cx.listener(move |this, _, _window, cx| {
                this.tab = ix;
                this.selected = None;
                this.error = None;
                cx.notify();
            }))
            .into_any_element()
    }

    pub(super) fn tip(&self, text: &str) -> AnyElement {
        div()
            .px(px(14.))
            .py(px(8.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(rgb(MUTED()))
            .whitespace_normal()
            .child(text.to_owned())
            .into_any_element()
    }
}
