//! RunPlugin 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel
                    .w(px(320.))
                    .max_h(px(380.))
                    .overflow_y_scroll();
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(7.))
                        .text_size(px(m3::TYPE_LABEL_M))
                        .font_medium()
                        .text_color(rgb(MUTED()))
                        .child(tr_static("选择要执行的插件")),
                );
                let plugins = self
                    .state
                    .as_ref()
                    .map(|s| s.tool_plugins.as_ref().clone())
                    .unwrap_or_default();
                if plugins.is_empty() {
                    panel = panel.child(
                        div()
                            .px(px(12.))
                            .py(px(10.))
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("尚未安装工具插件")),
                    );
                }
                for plugin in plugins {
                    let plugin_id = plugin.id.clone();
                    let subtitle = if plugin.description.trim().is_empty() {
                        format!("{} · {}", plugin.version, plugin.runtime)
                    } else {
                        format!("{} · {}", plugin.version, plugin.description)
                    };
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(format!("tool-plugin-{}", plugin.id).into()))
                            .test_support()
                            .occlude()
                            .min_h(px(42.))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(m3::SHAPE_M))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .cursor_pointer()
                            .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                            .active(|s| s.bg(glass(SELECT_BG(), 0xA6)))
                            .child(
                                div()
                                    .size(px(28.))
                                    .rounded(px(m3::SHAPE_S))
                                    .bg(rgb(CYAN_BG()))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Puzzle)
                                            .w(px(15.))
                                            .h(px(15.))
                                            .text_color(rgb(ACCENT_COLOR())),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(1.))
                                    .child(
                                        div()
                                            .text_size(px(m3::TYPE_BODY_M))
                                            .font_medium()
                                            .text_color(rgb(TEXT()))
                                            .truncate()
                                            .child(plugin.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(m3::TYPE_LABEL_S))
                                            .text_color(rgb(MUTED()))
                                            .truncate()
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                Icon::new(IconName::Play)
                                    .w(px(15.))
                                    .h(px(15.))
                                    .flex_shrink_0()
                                    .text_color(rgb(ACCENT_COLOR())),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_dropdown = None;
                                this.dispatch(
                                    AppCommand::RunToolPlugin(plugin_id.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    );
                }
        panel
    }
}