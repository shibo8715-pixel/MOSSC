//! Language 下拉浮层内容。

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
                        .child(tr_static("选择语言")),
                );
                let (current_language, languages) = self
                    .state
                    .as_ref()
                    .map(|s| (s.language.clone(), s.languages.as_ref().clone()))
                    .unwrap_or_default();
                // 当前生效的是内置中文/英文时归入“跟随系统”；外部语言包按 id 高亮。
                let current_id = if languages
                    .iter()
                    .any(|l| l.id.eq_ignore_ascii_case(&current_language))
                {
                    current_language.clone()
                } else {
                    "auto".to_owned()
                };
                let mut rows: Vec<(String, String)> = vec![(
                    "auto".to_owned(),
                    tr("跟随系统（自动检测系统语言）").to_string(),
                )];
                rows.extend(
                    languages
                        .iter()
                        .map(|l| (l.id.clone(), l.name.clone())),
                );
                for (code, label) in rows {
                    let is_current = code.eq_ignore_ascii_case(&current_id);
                    let code_click = code.clone();
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(format!("language-select-{code}").into()))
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
                                Icon::new(IconName::Languages)
                                    .w(px(14.))
                                    .h(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(if is_current {
                                        ACCENT_COLOR()
                                    } else {
                                        MUTED()
                                    })),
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
                                this.hover_summary = SummaryHover::None;
                                this.dispatch(
                                    AppCommand::SetLanguage(code_click.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    );
                }
        panel
    }
}