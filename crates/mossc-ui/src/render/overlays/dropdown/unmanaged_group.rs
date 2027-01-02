//! UnmanagedGroup 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel
                    .w(px(280.))
                    .max_h(px(360.))
                    .overflow_y_scroll();
                let current_group = self.mod_group.clone();
                let separator_groups = self
                    .state
                    .as_ref()
                    .map(|s| available_mod_separators(s.as_ref()))
                    .unwrap_or_default();
                let mods = self
                    .state
                    .as_ref()
                    .map(|s| s.mods.clone())
                    .unwrap_or_default();
                let ordinary_total = mods.iter().filter(|m| m.kind.is_ordinary()).count();
                let none_current = current_group.is_none();
                panel = panel
                    .child(
                        div()
                            .px(px(12.))
                            .pt(px(4.))
                            .pb(px(6.))
                            .text_size(px(m3::TYPE_LABEL_M))
                            .font_medium()
                            .text_color(rgb(MUTED()))
                            .child(tr_static("模组分组（按分组符筛选，不写盘）")),
                    )
                    .child(
                        div()
                            .id("dropdown-group-none")
                            .test_support()
                            .h(px(40.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .rounded(px(m3::SHAPE_M))
                            .when(none_current, |d| d.bg(glass(SELECT_BG(), 0xCC)))
                            .cursor_pointer()
                            .hover(|s| s.bg(glass(SELECT_BG(), 0xDC)))
                            .active(|s| s.bg(glass(SELECT_BG(), 0xE8)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.select_mod_group(None, cx);
                                this.status_text = "已切换为全部模组".into();
                                this.status_is_error = false;
                                cx.notify();
                            }))
                            .child(
                                div().w(px(16.)).flex().justify_center().child(
                                    Icon::new(if none_current {
                                        IconName::Check
                                    } else {
                                        IconName::Layers
                                    })
                                    .w(px(16.))
                                    .h(px(16.))
                                    .text_color(rgb(if none_current { ACCENT_COLOR() } else { MUTED() })),
                                ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(m3::TYPE_BODY_M))
                                    .when(none_current, |d| d.font_medium())
                                    .text_color(rgb(if none_current { ON_SELECT() } else { TEXT() }))
                                    .child(tr_static("全部模组")),
                            )
                            .child(
                                div()
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .text_color(rgb(MUTED()))
                                    .child(format!("{ordinary_total}")),
                            ),
                    );
                if separator_groups.is_empty() {
                    panel = panel.child(
                        div()
                            .px(px(12.))
                            .py(px(10.))
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(tr_static("未检测到分组符（modlist.txt 中未定义分组）")),
                    );
                }
                for group in separator_groups {
                    let count = group.count;
                    let separator_name = group.name;
                    let is_current = current_group
                        .as_deref()
                        .is_some_and(|g| g.eq_ignore_ascii_case(&separator_name));
                    let p_click = separator_name.clone();
                    let p_id = separator_name.to_lowercase().replace(' ', "_");
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(format!("dropdown-group-{p_id}").into()))
                            .test_support()
                            .h(px(40.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .rounded(px(m3::SHAPE_M))
                            .when(is_current, |d| d.bg(glass(SELECT_BG(), 0xCC)))
                            .cursor_pointer()
                            .hover(|s| s.bg(glass(SELECT_BG(), 0xDC)))
                            .active(|s| s.bg(glass(SELECT_BG(), 0xE8)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let label = p_click.clone();
                                this.select_mod_group(Some(p_click.clone()), cx);
                                this.status_text = format!("已按分组符分组「{label}」显示");
                                this.status_is_error = false;
                                cx.notify();
                            }))
                            .child(
                                div().w(px(16.)).flex().justify_center().child(
                                    Icon::new(if is_current { IconName::Check } else { IconName::Folder })
                                        .w(px(16.))
                                        .h(px(16.))
                                        .text_color(rgb(if is_current { ACCENT_COLOR() } else { MUTED() })),
                                ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(m3::TYPE_BODY_M))
                                    .when(is_current, |d| d.font_medium())
                                    .text_color(rgb(if is_current { ON_SELECT() } else { TEXT() }))
                                    .child(separator_name),
                            )
                            .child(
                                div()
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .text_color(rgb(MUTED()))
                                    .child(format!("{count}")),
                            ),
                    );
                }
        panel
    }
}