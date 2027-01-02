//! PluginGroup 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel.w(px(272.));
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .text_size(px(m3::TYPE_LABEL_M))
                        .font_medium()
                        .text_color(rgb(MUTED()))
                        .child("插件分组筛选（与搜索叠加，不写盘）"),
                );
                let current = self.plugin_group;
                let plugins = self
                    .state
                    .as_ref()
                    .map(|s| s.plugins.clone())
                    .unwrap_or_default();
                for group in PluginGroup::ALL {
                    let count = plugins.iter().filter(|p| group.matches(p)).count();
                    let is_current = group == current;
                    panel = panel.child(
                        div()
                            .id(format!("dropdown-plugin-group-{}", group.key()))
                            .test_support()
                            .occlude()
                            .h(px(40.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .rounded(px(m3::SHAPE_M))
                            .cursor_pointer()
                            .when(is_current, |d| d.bg(glass(SELECT_BG(), 0xCC)))
                            .hover(|s| {
                                s.bg(if is_current {
                                    glass(SELECT_BG(), 0xDC)
                                } else {
                                    glass(HOVER(), 0xB8)
                                })
                            })
                            .active(|s| s.bg(glass(SELECT_BG(), 0xA6)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_dropdown = None;
                                this.hover_summary = SummaryHover::None;
                                this.plugin_group = group;
                                this.rebuild_plugin_view();
                                let visible = this.plugin_view.len();
                                this.status_text = format!(
                                    "插件分组已切换为“{}”（当前显示 {} 项）",
                                    group.trigger_label(),
                                    visible
                                );
                                this.status_is_error = false;
                                cx.notify();
                            }))
                            .child(
                                div().w(px(16.)).flex_shrink_0().child(if is_current {
                                    Icon::new(IconName::Check)
                                        .w(px(16.))
                                        .h(px(16.))
                                        .text_color(rgb(ACCENT_COLOR()))
                                        .into_any_element()
                                } else {
                                    div().into_any_element()
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(m3::TYPE_BODY_M))
                                    .text_color(rgb(if is_current { ON_SELECT() } else { TEXT() }))
                                    .when(is_current, |d| d.font_medium())
                                    .child(group.label()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .text_color(rgb(MUTED()))
                                    .child(format!("{count}")),
                            ),
                    );
                }
        panel
    }
}