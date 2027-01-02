//! Theme 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel.w(px(220.));
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .text_size(px(m3::TYPE_LABEL_M))
                        .font_medium()
                        .text_color(rgb(MUTED()))
                        .child(tr_static("选择主题")),
                );
                let current_theme = self
                    .state
                    .as_ref()
                    .map(|s| s.theme.clone())
                    .unwrap_or_default();
                let mut rows: Vec<(String, String, u32)> = vec![
                    ("blue".to_owned(), tr("蓝色").to_string(), 0x3B82F6),
                    ("purple".to_owned(), tr("紫色").to_string(), 0x8B5CF6),
                    ("red".to_owned(), tr("红色").to_string(), 0xEF4444),
                    ("green".to_owned(), tr("绿色").to_string(), 0x22C55E),
                    ("dark".to_owned(), tr("深色").to_string(), 0x1E293B),
                ];
                if let Some(state) = self.state.as_ref() {
                    for t in state.themes.iter() {
                        rows.push((t.id.clone(), t.name.clone(), ACCENT_COLOR()));
                    }
                }
                for (code, label, swatch) in rows {
                    let is_current = current_theme == code
                        || (code == "blue" && current_theme == "light");
                    let code_click = code.clone();
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(format!("theme-select-{code}").into()))
                            .test_support()
                            .occlude()
                            .h(px(36.))
                            .px(px(10.))
                            .rounded(px(m3::SHAPE_S))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .when(is_current, |d| d.bg(glass(SELECT_BG(), 0xE8)))
                            .hover(|s| s.bg(glass(SELECT_BG(), 0xA6)))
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
                                    .size(px(10.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(swatch)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(m3::TYPE_BODY_M))
                                    .when(is_current, |d| d.font_medium())
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(label),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_dropdown = None;
                                this.dispatch(AppCommand::SetTheme(code_click.clone()), window, cx);
                            })),
                    );
                }
        panel
    }
}