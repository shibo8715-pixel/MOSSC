//! 整合包页签渲染。

use super::*;

impl MosscWindow {
    pub(crate) fn render_packages_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        let total = state.archives.len();
        let running = state.phase.is_running();
        let query = self.archive_filter.trim().to_lowercase();
        let filtered: Vec<mossc_app::ArchiveRow> = state
            .archives
            .iter()
            .filter(|a| {
                query.is_empty()
                    || a.path.to_lowercase().contains(&query)
                    || a.source.to_lowercase().contains(&query)
                    || a.format.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        let mut col = div()
            .id("packages-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px(px(16.))
            .py(px(12.))
            .gap(px(8.))
            .child(section_header(
                IconName::Package,
                format!(
                    "{}（{} / {}）",
                    tr_static("封装包"),
                    filtered.len(),
                    total
                ),
                Some(tr_static(
                    "虚拟 Data 中的归档文件（游戏本体 → 已启用模组 → Overwrite）；同名路径仅显示最终生效层。",
                ).to_owned()),
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .h(px(24.))
                                .px(px(9.))
                                .rounded_full()
                                .bg(glass(SURFACE_LOW(), 0xD8))
                                .border_1()
                                .border_color(glass(BORDER_SOFT(), 0x99))
                                .flex()
                                .items_center()
                                .text_size(px(m3::TYPE_LABEL_S))
                                .font_medium()
                                .text_color(rgb(MUTED()))
                                .child("BSA / BA2 归档"),
                        )
                        .child(
                            Button::new("btn-pack-bsa")
                                .primary()
                                .compact()
                                .rounded(px(m3::SHAPE_FULL))
                                .icon(IconName::Package)
                                .label(tr_static("压缩 BSA…"))
                                .disabled(running)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.dispatch(
                                        AppCommand::BrowseBsaPackFolder(None),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .into_any_element(),
                ),
            ))
            .child(
                div()
                    .h(px(34.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .rounded(px(m3::SHAPE_FULL))
                    .bg(glass(PANEL(), 0xC8))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0xCC))
                    .shadow_sm()
                    .child(
                        Icon::new(IconName::Search)
                            .w(px(15.))
                            .h(px(15.))
                            .text_color(rgb(MUTED())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                                let focused = this
                                    .inputs
                                    .archive_filter
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window);
                                if focused {
                                    window.blur(cx);
                                    cx.notify();
                                }
                            }))
                            .child(Input::new(&self.inputs.archive_filter).aria_label("筛选封装包")),
                    ),
            );
        if filtered.is_empty() {
            col = col.child(empty_state(if total == 0 {
                "当前虚拟 Data 中没有 BSA / BA2 归档"
            } else {
                "没有匹配筛选条件的封装包"
            }));
        }
        let list = div()
            .id("packages-list")
            .flex()
            .flex_col()
            .w_full()
            .gap(px(6.))
            .pb(px(6.));
        let mut list = list;
        for (ix, a) in filtered.into_iter().enumerate() {
            let is_overwrite = a.source == "Overwrite";
            let is_bsa = a.format.eq_ignore_ascii_case("BSA") && !a.full_path.is_empty();
            let extract_path = a.full_path.clone();
            let extract_btn = if is_bsa {
                div()
                    .child(
                        Button::new(ElementId::Name(format!("archive-extract-{ix}").into()))
                            .outline()
                            .compact()
                            .rounded(px(m3::SHAPE_FULL))
                            .label(tr_static("解压"))
                            .disabled(running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_confirm(
                                    PendingAction::ExtractBsa(extract_path.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            list = list.child(
                div()
                    .id(ElementId::Name(format!("archive-row-{ix}").into()))
                    .test_support()
                    .min_h(px(52.))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(m3::SHAPE_M))
                    .bg(if is_overwrite {
                        glass(CYAN_BG(), 0xCC)
                    } else {
                        glass(PANEL(), 0x96)
                    })
                    .border_1()
                    .border_color(if is_overwrite {
                        glass(ACCENT_COLOR(), 0x4D)
                    } else {
                        glass(BORDER_SOFT(), 0x80)
                    })
                    .hover(|s| {
                        s.bg(glass(HOVER(), 0xA6))
                            .border_color(glass(ACCENT_COLOR(), 0x55))
                    })
                    .active(|s| s.bg(glass(SELECT_BG(), 0xA8)))
                    .child(
                        Icon::new(IconName::Package)
                            .w(px(18.))
                            .h(px(18.))
                            .flex_shrink_0()
                            .text_color(rgb(if is_overwrite { ACCENT_COLOR() } else { MUTED() })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .truncate()
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .child(a.path.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_size(px(m3::TYPE_BODY_S))
                                    .text_color(rgb(MUTED()))
                                    .child(format!(
                                        "来源：{} · {}",
                                        a.source,
                                        format_archive_size(a.size)
                                    )),
                            ),
                    )
                    .child(extract_btn)
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(m3::SHAPE_FULL))
                            .bg(glass(SELECT_BG(), 0xCC))
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_medium()
                            .text_color(rgb(ON_SELECT()))
                            .child(a.format.clone()),
                    ),
            );
        }
        col = col.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(
                    div()
                        .id("packages-scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.packages_scroll)
                        .child(list),
                )
                .child(self.render_aux_scrollbar(AuxScroll::Packages, cx)),
        );
        col.into_any_element()
    }
}
