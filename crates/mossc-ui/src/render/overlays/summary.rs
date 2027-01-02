//! 已激活统计明细浮层与更多菜单项。

use super::*;

impl MosscWindow {
    /// 列出“已激活”统计的悬浮明细面板：
    /// 模组统计为 类型 × 全部（单列），插件统计为 类型 ×（已激活 / 总计）。
    pub(crate) fn render_summary_popup(&self, kind: SummaryHover) -> AnyElement {
        let (spec, title, col_a, col_b, rows): (
            FloatingSpec,
            &'static str,
            &'static str,
            Option<&'static str>,
            Vec<(&'static str, usize, Option<usize>)>,
        ) = match kind {
            SummaryHover::Mods => {
                let s: ModSummary = self.mod_summary;
                (
                    FloatingSpec {
                        panel_id: "summary-popup-mods",
                        anchor_id: "mod-active-summary",
                        base_w: 196.,
                        grow_to_anchor: false,
                        placement: Placement::Below,
                        align: Align::End,
                        bottom_anchored_anim: false,
                    },
                    "模组统计",
                    "全部",
                    None,
                    vec![
                        ("激活的模组", s.enabled, None),
                        ("普通模组总数", s.mods, None),
                        ("未受管理 / DLC", s.unmanaged, None),
                        ("分组符", s.separators, None),
                        ("排序备份", s.backups, None),
                    ],
                )
            }
            SummaryHover::Plugins => {
                let s: PluginSummary = self.plugin_summary;
                (
                    FloatingSpec {
                        panel_id: "summary-popup-plugins",
                        anchor_id: "plugin-active-summary",
                        base_w: 304.,
                        grow_to_anchor: false,
                        placement: Placement::Below,
                        align: Align::End,
                        bottom_anchored_anim: false,
                    },
                    "插件统计",
                    "已激活",
                    Some("总计"),
                    vec![
                        ("所有插件", s.active, Some(s.total)),
                        ("ESMs", s.esm_active, Some(s.esm)),
                        ("ESPs", s.esp_active, Some(s.esp)),
                        ("ESMs+ESPs", s.esm_active + s.esp_active, Some(s.esm + s.esp)),
                        ("ESHs", s.esh_active, Some(s.esh)),
                        ("ESLs", s.esl_active, Some(s.esl)),
                    ],
                )
            }
            SummaryHover::None => return div().into_any_element(),
        };
        // 悬浮明细同样按触发统计徽标的真实包围盒定位，未捕获时不渲染（不写死坐标）。
        let Some(bounds) = self.anchor_bounds(spec.anchor_id) else {
            return div().into_any_element();
        };
        let (panel_w, x, y, from_bottom) = place_floating(
            &spec,
            bounds,
            self.last_window_width.max(1.),
            self.last_window_height.max(1.),
        );
        let id = spec.panel_id;
        let num_col = |value: usize, accent: bool| {
            div()
                .w(px(68.))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_size(px(m3::TYPE_LABEL_L))
                .font_medium()
                .text_color(if accent { rgb(ACCENT_COLOR()) } else { rgb(TEXT()) })
                .child(value.to_string())
        };
        let mut panel = div()
            .id(id)
            .test_support()
            .absolute()
            .w(px(panel_w))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .rounded(px(m3::SHAPE_L))
            // 浮层使用不透明实体底，避免下方列表文字透出叠影。
            .bg(rgb(PANEL()))
            .border_1()
            .border_color(glass_line(0xCC))
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .child(
                div()
                    .px(px(8.))
                    .pb(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(3.))
                            .h(px(11.))
                            .rounded_full()
                            .bg(rgb(ACCENT_COLOR())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(m3::TYPE_LABEL_M))
                            .font_medium()
                            .text_color(rgb(MUTED()))
                            .child(title),
                    )
                    .child(
                        div()
                            .w(px(68.))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .text_size(px(m3::TYPE_LABEL_S))
                            .text_color(rgb(MUTED()))
                            .child(col_a),
                    )
                    .when_some(col_b, |d, col_b| {
                        d.child(
                            div()
                                .w(px(68.))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .text_size(px(m3::TYPE_LABEL_S))
                                .text_color(rgb(MUTED()))
                                .child(col_b),
                        )
                    }),
            );
        panel = if from_bottom {
            panel.left(px(x)).bottom(px(y))
        } else {
            panel.left(px(x)).top(px(y))
        };
        for (label, a, b) in rows {
            panel = panel.child(
                div()
                    .h(px(32.))
                    .px(px(8.))
                    .rounded(px(m3::SHAPE_S))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(TEXT()))
                            .child(label),
                    )
                    .child(num_col(a, false))
                    .when_some(b, |d, b| d.child(num_col(b, true))),
            );
        }
        panel
            .with_animation(
                ElementId::Name(format!("overlay-{id}").into()),
                motion(m3::DUR_OVERLAY),
                |el, t| el.opacity(t).mt(px(-5.0 * (1.0 - t))),
            )
            .into_any_element()
    }

    // ───────────────────────── 下拉浮层 / 通知浮层 ─────────────────────────

    pub(crate) fn more_menu_item(
        &self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let listener = cx.listener(move |this, _, window, cx| action(this, window, cx));
        div()
            .id(id)
            .test_support()
            .occlude()
            .h(px(40.))
            .px(px(12.))
            .rounded(px(m3::SHAPE_M))
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .hover(|s| s.bg(glass(HOVER(), 0xB8)))
            .active(|s| s.bg(glass(SELECT_BG(), 0xB8)))
            .child(Icon::new(icon).w(px(16.)).h(px(16.)).text_color(rgb(MUTED())))
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_M))
                    .text_color(rgb(TEXT()))
                    .child(label),
            )
            .on_click(listener)
            .into_any_element()
    }
}
