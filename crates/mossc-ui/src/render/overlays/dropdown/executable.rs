//! Executable 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel
                    .w(px(380.))
                    .max_h(px(360.))
                    .overflow_y_scroll();
                let exes = self
                    .state
                    .as_ref()
                    .map(|s| s.executables.clone())
                    .unwrap_or_default();
                let current_idx = self.state.as_ref().and_then(|s| s.selected_executable);
                if exes.is_empty() {
                    panel = panel.child(
                        div()
                            .px(px(12.))
                            .py(px(10.))
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(MUTED()))
                            .child("没有可执行程序"),
                    );
                }
                for (ix, e) in exes.into_iter().enumerate() {
                    let is_current = current_idx == Some(ix);
                    let icon_el = if let Some(path) = e.icon_path.as_ref() {
                        img(std::path::PathBuf::from(path))
                            .w(px(24.))
                            .h(px(24.))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element()
                    } else {
                        Icon::new(IconName::SquarePlay)
                            .w(px(19.))
                            .h(px(19.))
                            .text_color(rgb(ACCENT_COLOR()))
                            .into_any_element()
                    };
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(format!("dropdown-exe-{ix}").into()))
                            .test_support()
                            .occlude()
                            .relative()
                            .min_h(px(48.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .py(px(6.))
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
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_dropdown = None;
                                this.dispatch(AppCommand::SelectExecutable(ix), window, cx);
                            }))
                            .child(
                                div().w(px(16.)).child(if is_current {
                                    Icon::new(IconName::Check).w(px(16.)).h(px(16.)).text_color(rgb(ACCENT_COLOR())).into_any_element()
                                } else {
                                    div().into_any_element()
                                }),
                            )
                            .child(
                                div()
                                    .size(px(28.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_el),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(m3::TYPE_BODY_M))
                                            .text_color(rgb(if is_current { ON_SELECT() } else { TEXT() }))
                                            .when(is_current, |d| d.font_medium())
                                            .child(e.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(m3::TYPE_BODY_S))
                                            .text_color(rgb(MUTED()))
                                            .truncate()
                                            .child(e.binary.clone()),
                                    ),
                            ),
                    );
                }
        panel
    }
}