//! Instance 下拉浮层内容。

use super::*;

pub(super) trait Panel {
    fn fill(&mut self, panel: PanelEl, cx: &mut Context<Self>) -> PanelEl where Self: Sized;
}

impl Panel for MosscWindow {
    fn fill(&mut self, mut panel: PanelEl, cx: &mut Context<Self>) -> PanelEl {
                panel = panel
                    .w(px(310.))
                    .max_h(px(360.))
                    .overflow_y_scroll();
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .text_size(px(m3::TYPE_LABEL_M))
                        .font_medium()
                        .text_color(rgb(MUTED()))
                        .child(tr_static("切换实例")),
                );
                let snapshot = self.instance_manager.clone();
                let state_ini = self
                    .state
                    .as_ref()
                    .map(|s| s.instance_path.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let instances = snapshot.as_ref().map(|d| d.instances.clone()).unwrap_or_default();
                if instances.is_empty() {
                    panel = panel.child(
                        div()
                            .px(px(12.))
                            .py(px(10.))
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("没有可用实例")),
                    );
                }
                for inst in instances {
                    let is_current = if let Some(data) = snapshot.as_ref() {
                        inst.is_current || inst.ini_path.eq_ignore_ascii_case(&data.current_ini)
                    } else {
                        inst.ini_path.replace('\\', "/").eq_ignore_ascii_case(&state_ini)
                    };
                    let ini_path = inst.ini_path.clone();
                    let inst_name = inst.name.clone();
                    let row_id = format!("dropdown-instance-{}", inst.name);
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(row_id.into()))
                            .test_support()
                            .occlude()
                            .min_h(px(46.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(12.))
                            .py(px(5.))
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
                                if !is_current {
                                    this.dispatch(AppCommand::SwitchInstance(ini_path.clone()), window, cx);
                                }
                                cx.notify();
                            }))
                            .child(
                                div().w(px(16.)).child(if is_current {
                                    Icon::new(IconName::Check)
                                        .w(px(16.))
                                        .h(px(16.))
                                        .text_color(rgb(ACCENT_COLOR()))
                                        .into_any_element()
                                } else {
                                    Icon::new(IconName::FolderTree)
                                        .w(px(15.))
                                        .h(px(15.))
                                        .text_color(rgb(MUTED()))
                                        .into_any_element()
                                }),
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
                                            .truncate()
                                            .child(inst_name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(m3::TYPE_BODY_S))
                                            .text_color(rgb(MUTED()))
                                            .truncate()
                                            .child(inst.location.clone()),
                                    ),
                            )
                            .when(is_current, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(glass(ACCENT_COLOR(), 0x22))
                                        .text_size(px(10.))
                                        .font_medium()
                                        .text_color(rgb(ACCENT_COLOR()))
                                        .child(tr_static("当前")),
                                )
                            }),
                    );
                }
        panel
    }
}