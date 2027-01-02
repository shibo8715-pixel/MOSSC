//! Prefix Manager 四个功能页签（类别顺序、定点插入、批量前缀、检查修复）与确认预览遮罩。

use super::*;

impl PrefixApp {
    pub(super) fn render_order_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let plan = compute_plan(&self.blocks, self.reletter, self.renumber);
        let (mapping, plan_error): (HashMap<String, String>, Option<String>) = match plan {
            Ok((pairs, _)) => (pairs.into_iter().collect(), None),
            Err(e) => (HashMap::new(), Some(e)),
        };
        let blocks = self.blocks.clone();
        let selected = self.selected;
        let mut list = Self::scroll_list("pm-order-list", 6., 2., true)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .px(px(10.))
                    .text_size(px(11.))
                    .font_medium()
                    .text_color(rgb(MUTED()))
                    .child(div().flex_1().child("当前名称 / 类别"))
                    .child(div().w(px(300.)).child("应用后（实时预览）")),
            );
        for (bi, b) in blocks.iter().enumerate() {
            let head_letter = if b.letter.is_empty() {
                "…".to_owned()
            } else {
                b.letter.clone()
            };
            let head_name = format!("{head_letter} · {}    ({} 个 Mod)", b.label, b.items.len());
            let after = b
                .sep
                .as_ref()
                .map(|s| mapping.get(&s.name).cloned().unwrap_or_else(|| s.name.clone()))
                .unwrap_or_default();
            let is_sel = selected == Some(Sel::Block(bi));
            list = list.child(
                div()
                    .id(ElementId::Name(format!("pm-block-{bi}").into()))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .when(is_sel, |d| d.bg(glass(SELECT_BG(), 0xDD)))
                    .when(!is_sel, |d| d.hover(|s| s.bg(rgb(HOVER()))))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.selected = Some(Sel::Block(bi));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .child(head_name),
                    )
                    .child(
                        div()
                            .w(px(300.))
                            .flex_shrink_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(ACCENT_COLOR()))
                            .child(after),
                    ),
            );
            for (j, e) in b.items.iter().enumerate() {
                let after = mapping.get(&e.name).cloned().unwrap_or_else(|| e.name.clone());
                let mismatch = e.cat.is_empty() || e.cat != b.letter;
                let is_sel = selected == Some(Sel::Item(bi, j));
                list = list.child(
                    div()
                        .id(ElementId::Name(format!("pm-item-{bi}-{j}").into()))
                        .h(px(32.))
                        .pl(px(30.))
                        .pr(px(10.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .when(is_sel, |d| d.bg(glass(SELECT_BG(), 0xDD)))
                        .when(!is_sel, |d| d.hover(|s| s.bg(rgb(HOVER()))))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.selected = Some(Sel::Item(bi, j));
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .when(mismatch, |d| d.text_color(rgb(DANGER())))
                                .when(!mismatch, |d| d.text_color(rgb(TEXT())))
                                .child(e.name.clone()),
                        )
                        .child(
                            div()
                                .w(px(300.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(if after == e.name {
                                    MUTED()
                                } else {
                                    GREEN_BAR()
                                }))
                                .child(after),
                        ),
                );
            }
        }
        let has_sel = self.selected.is_some();
        let mut toolbar = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(8.))
            .child(self.action_button(
                "pm-up",
                "⬆ 上移",
                false,
                false,
                !has_sel,
                cx,
                |this, _| this.move_selected(-1, None),
            ))
            .child(self.action_button(
                "pm-down",
                "⬇ 下移",
                false,
                false,
                !has_sel,
                cx,
                |this, _| this.move_selected(1, None),
            ))
            .child(self.action_button(
                "pm-top",
                "⤒ 置顶",
                false,
                false,
                !has_sel,
                cx,
                |this, _| this.move_selected(0, Some("top")),
            ))
            .child(self.action_button(
                "pm-bottom",
                "⤓ 置底",
                false,
                false,
                !has_sel,
                cx,
                |this, _| this.move_selected(0, Some("bottom")),
            ))
            .child(div().flex_1())
            .child(self.check_chip(
                "pm-chk-reletter",
                "重新分配类别字母",
                self.reletter,
                cx,
                |this| this.reletter = !this.reletter,
            ))
            .child(self.check_chip(
                "pm-chk-renumber",
                "块内重新编号",
                self.renumber,
                cx,
                |this| this.renumber = !this.renumber,
            ))
            .child(self.action_button(
                "pm-apply-order",
                "✓ 预览并应用",
                true,
                false,
                plan_error.is_some(),
                cx,
                |this, _| this.prepare_order_plan(),
            ));
        if let Some(err) = plan_error {
            toolbar = toolbar.child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(DANGER()))
                    .child(err),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.tip("选中一行后移动：类别行 = 整块移动，Mod 行 = 块内移动；右侧“应用后”是实时新名称预览。红色表示没有前缀或字母与所在类别不一致。"))
            .child(div().flex_1().min_h_0().px(px(14.)).child(list))
            .child(toolbar)
            .into_any_element()
    }

    // ─────────────── ② 插入到指定位置 ───────────────

    pub(super) fn render_insert_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let blocks = self.blocks.clone();
        let anchor_cur = self.insert_anchor;
        let mut anchor_list = Self::scroll_list("pm-anchor-list", 6., 2., false);
        for (bi, b) in blocks.iter().enumerate() {
            let letter = if b.letter.is_empty() {
                "·".to_owned()
            } else {
                b.letter.clone()
            };
            let head = format!("【{letter} · {}】块首", b.label);
            let is_sel = anchor_cur == Some((bi, NO_ANCHOR));
            anchor_list = anchor_list.child(
                div()
                    .id(ElementId::Name(format!("pm-anchor-{bi}-start").into()))
                    .h(px(32.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_medium()
                    .when(is_sel, |d| d.bg(glass(SELECT_BG(), 0xDD)).text_color(rgb(ON_SELECT())))
                    .when(!is_sel, |d| d.text_color(rgb(TEXT())).hover(|s| s.bg(rgb(HOVER()))))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.insert_anchor = Some((bi, NO_ANCHOR));
                        this.error = None;
                        cx.notify();
                    }))
                    .child(head),
            );
            for (j, e) in b.items.iter().enumerate() {
                let is_sel = anchor_cur == Some((bi, j));
                anchor_list = anchor_list.child(
                    div()
                        .id(ElementId::Name(format!("pm-anchor-{bi}-{j}").into()))
                        .h(px(30.))
                        .pl(px(28.))
                        .pr(px(10.))
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .when(is_sel, |d| d.bg(glass(SELECT_BG(), 0xDD)).text_color(rgb(ON_SELECT())))
                        .when(!is_sel, |d| d.text_color(rgb(TEXT())).hover(|s| s.bg(rgb(HOVER()))))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.insert_anchor = Some((bi, j));
                            this.error = None;
                            cx.notify();
                        }))
                        .child(format!("{}  之后", e.name)),
                );
            }
        }
        let mut mod_list = Self::scroll_list("pm-insert-mods", 6., 2., false);
        let mod_names: Vec<String> = self
            .model
            .current_order()
            .into_iter()
            .filter(|n| !is_separator_name(n))
            .collect();
        for (ix, name) in mod_names.iter().enumerate() {
            let checked = self.insert_selected.contains(name);
            let n = name.clone();
            mod_list = mod_list.child(
                div()
                    .id(ElementId::Name(format!("pm-insert-mod-{ix}").into()))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER())))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        Self::toggle_set(&mut this.insert_selected, &n);
                        cx.notify();
                    }))
                    .child(Self::check_mark(checked))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(TEXT()))
                            .child(name.clone()),
                    ),
            );
        }
        let all_names = mod_names.clone();
        let all_for_clear = mod_names.clone();
        let sel_count = self.insert_selected.len();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.tip("把选中的 Mod 插到指定位置（例如“C05-TrueHUD 之后”就会落在 C05 和 C06 之间）；插入后自动重编号并同步列表顺序。"))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(14.))
                    .flex()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(390.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(rgb(MUTED()))
                                    .child("插入位置"),
                            )
                            .child(anchor_list),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(rgb(MUTED()))
                                    .child(format!("要插入的 Mod（已选 {sel_count} 个，按列表顺序插入）")),
                            )
                            .child(mod_list),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .child(self.action_button(
                        "pm-insert-all",
                        "全选",
                        false,
                        false,
                        false,
                        cx,
                        move |this, _| this.insert_selected.extend(all_names.iter().cloned()),
                    ))
                    .child(self.action_button(
                        "pm-insert-none",
                        "取消全选",
                        false,
                        false,
                        false,
                        cx,
                        move |this, _| this.insert_selected.retain(|n| !all_for_clear.contains(n)),
                    ))
                    .child(div().flex_1())
                    .child(self.action_button(
                        "pm-insert-apply",
                        "✓ 预览并插入",
                        true,
                        false,
                        false,
                        cx,
                        |this, _| this.prepare_insert(),
                    )),
            )
            .into_any_element()
    }

    // ─────────────── ③ 批量加/改前缀 ───────────────

    pub(super) fn render_prefix_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mod_names: Vec<String> = self
            .model
            .current_order()
            .into_iter()
            .filter(|n| !is_separator_name(n))
            .collect();
        let mut mod_list = Self::scroll_list("pm-prefix-mods", 6., 2., false);
        for (ix, name) in mod_names.iter().enumerate() {
            let checked = self.prefix_selected.contains(name);
            let n = name.clone();
            mod_list = mod_list.child(
                div()
                    .id(ElementId::Name(format!("pm-prefix-mod-{ix}").into()))
                    .h(px(30.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER())))
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        Self::toggle_set(&mut this.prefix_selected, &n);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(34.))
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED()))
                            .child(format!("{:>3}", ix + 1)),
                    )
                    .child(Self::check_mark(checked))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(TEXT()))
                            .child(name.clone()),
                    ),
            );
        }
        let all_for_all = mod_names.clone();
        let all_for_invert = mod_names.clone();
        let sel_count = self.prefix_selected.len();
        let letter_now = self.prefix_letter;
        let start_now = self.prefix_start;
        let letters = available_letters();
        let mut letter_grid = div().flex().flex_col().gap(px(4.));
        for row in letters.chunks(12) {
            let mut row_el = div().flex().items_center().gap(px(4.));
            for c in row {
                let ch = *c;
                let active = ch == self.prefix_letter;
                row_el = row_el.child(
                    div()
                        .id(ElementId::Name(format!("pm-letter-{ch}").into()))
                        .size(px(28.))
                        .rounded(px(7.))
                        .border_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .font_medium()
                        .when(active, |d| {
                            d.bg(rgb(ACCENT_COLOR()))
                                .border_color(rgb(ACCENT_COLOR()))
                                .text_color(rgb(ON_PRIMARY()))
                        })
                        .when(!active, |d| {
                            d.bg(glass(PANEL(), 0xE0))
                                .border_color(rgb(BORDER()))
                                .text_color(rgb(TEXT()))
                                .hover(|s| s.bg(rgb(HOVER())))
                        })
                        .child(ch.to_string())
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.prefix_letter = ch;
                            this.error = None;
                            cx.notify();
                        })),
                );
            }
            letter_grid = letter_grid.child(row_el);
        }
        let start_card = div()
            .w(px(360.))
            .flex_shrink_0()
            .rounded(px(m3::SHAPE_M))
            .border_1()
            .border_color(rgb(BORDER_SOFT()))
            .bg(glass(PANEL(), 0xCC))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgb(MUTED()))
                            .child("前缀字母（已跳过 D / I / O）"),
                    ),
            )
            .child(letter_grid)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_medium()
                            .text_color(rgb(MUTED()))
                            .child("起始序号"),
                    )
                    .child(self.action_button(
                        "pm-start-minus10",
                        "-10",
                        false,
                        false,
                        start_now == 0,
                        cx,
                        |this, _| this.prefix_start = this.prefix_start.saturating_sub(10),
                    ))
                    .child(self.action_button(
                        "pm-start-minus1",
                        "-1",
                        false,
                        false,
                        start_now == 0,
                        cx,
                        |this, _| this.prefix_start = this.prefix_start.saturating_sub(1),
                    ))
                    .child(
                        div()
                            .min_w(px(48.))
                            .text_center()
                            .text_size(px(18.))
                            .font_semibold()
                            .text_color(rgb(ACCENT_COLOR()))
                            .child(format!("{start_now:02}")),
                    )
                    .child(self.action_button(
                        "pm-start-plus1",
                        "+1",
                        false,
                        false,
                        start_now >= 999,
                        cx,
                        |this, _| this.prefix_start = (this.prefix_start + 1).min(999),
                    ))
                    .child(self.action_button(
                        "pm-start-plus10",
                        "+10",
                        false,
                        false,
                        start_now >= 999,
                        cx,
                        |this, _| this.prefix_start = (this.prefix_start + 10).min(999),
                    )),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(rgb(MUTED()))
                    .child(format!(
                        "示例：{letter_now}{start_now:02}-模组名（自动补零）"
                    )),
            );
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.tip("给一批 Mod 统一换前缀：先勾选 Mod，再选择字母与起始序号，按当前列表顺序依次编号。只会改名，不改顺序。"))
            .child(
                div()
                    .px(px(14.))
                    .text_size(px(12.))
                    .font_medium()
                    .text_color(rgb(MUTED()))
                    .child(format!("选择要改前缀的 Mod（已选 {sel_count} 个）")),
            )
            .child(div().flex_1().min_h_0().px(px(14.)).child(mod_list))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .pt(px(6.))
                    .child(self.action_button(
                        "pm-prefix-all",
                        "全选",
                        false,
                        false,
                        false,
                        cx,
                        move |this, _| this.prefix_selected.extend(all_for_all.iter().cloned()),
                    ))
                    .child(self.action_button(
                        "pm-prefix-none",
                        "取消全选",
                        false,
                        false,
                        false,
                        cx,
                        move |this, _| this.prefix_selected.clear(),
                    ))
                    .child(self.action_button(
                        "pm-prefix-invert",
                        "反选",
                        false,
                        false,
                        false,
                        cx,
                        move |this, _| {
                            for n in &all_for_invert {
                                Self::toggle_set(&mut this.prefix_selected, n);
                            }
                        },
                    ))
                    .child(div().flex_1())
                    .child(self.action_button(
                        "pm-prefix-apply",
                        "✓ 预览并应用",
                        true,
                        false,
                        false,
                        cx,
                        |this, _| this.prepare_prefix(),
                    )),
            )
            .child(
                div()
                    .px(px(14.))
                    .pb(px(8.))
                    .pt(px(4.))
                    .child(start_card),
            )
            .into_any_element()
    }

    // ─────────────── ④ 检查与修复 ───────────────

    pub(super) fn render_check_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let issues = scan_issues(&self.blocks);
        let mut list = Self::scroll_list("pm-check-list", 12., 4., false);
        if issues.is_empty() {
            list = list.child(
                div()
                    .text_size(px(13.))
                    .font_medium()
                    .text_color(rgb(GREEN_BAR()))
                    .child("✅ 全部规范，没有发现问题。"),
            );
        } else {
            list = list.child(
                div()
                    .text_size(px(13.))
                    .font_semibold()
                    .text_color(rgb(DANGER()))
                    .child(format!("发现 {} 个问题：", issues.len())),
            );
            for (i, issue) in issues.iter().take(300).enumerate() {
                list = list.child(
                    div()
                        .id(ElementId::Name(format!("pm-issue-{i}").into()))
                        .rounded(px(6.))
                        .px(px(8.))
                        .py(px(5.))
                        .bg(glass(DANGER_CONTAINER(), 0x88))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(rgb(TEXT()))
                        .whitespace_normal()
                        .child(issue.clone()),
                );
            }
            if issues.len() > 300 {
                list = list.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED()))
                        .child(format!("… 还有 {} 条", issues.len() - 300)),
                );
            }
            list = list.child(
                div()
                    .pt(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(MUTED()))
                    .whitespace_normal()
                    .child("点“一键规范化”会按当前列表顺序重排编号并修正 separator 名字（不改变字母顺序）。"),
            );
        }
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.tip("检查类别字母、separator 命名、无前缀/错字母、序号重复/乱序/不连续。"))
            .child(div().flex_1().min_h_0().px(px(14.)).child(list))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .child(self.action_button(
                        "pm-check-rescan",
                        "重新检查",
                        false,
                        false,
                        false,
                        cx,
                        |this, _| {
                            this.reload_model(false);
                        },
                    ))
                    .child(div().flex_1())
                    .child(self.action_button(
                        "pm-check-fix",
                        "🔧 一键规范化",
                        true,
                        false,
                        issues.is_empty(),
                        cx,
                        |this, _| this.prepare_fix(),
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_pending_overlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.pending.clone()?;
        let changed: Vec<(String, String)> = p
            .pairs
            .iter()
            .filter(|(o, n)| o != n)
            .cloned()
            .collect();
        let order_before = self.model.current_order();
        let order_changed = p.order != order_before;
        let mut lines = div().flex().flex_col().gap(px(4.));
        if changed.is_empty() {
            lines = lines.child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(MUTED()))
                    .child("不修改名称。"),
            );
        } else {
            lines = lines.child(
                div()
                    .text_size(px(12.5))
                    .font_medium()
                    .text_color(rgb(TEXT()))
                    .child(format!("将修改 {} 个 Mod：", changed.len())),
            );
            for (idx, (old, new)) in changed.iter().take(120).enumerate() {
                lines = lines.child(
                    div()
                        .id(ElementId::Name(format!("pm-preview-{idx}").into()))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(6.))
                        .px(px(8.))
                        .py(px(4.))
                        .bg(glass(SURFACE_LOW(), 0xCC))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(TEXT()))
                                .child(old.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .text_color(rgb(MUTED()))
                                .child("→"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(ACCENT_COLOR()))
                                .child(new.clone()),
                        ),
                );
            }
            if changed.len() > 120 {
                lines = lines.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(MUTED()))
                        .child(format!("… 还有 {} 项未显示", changed.len() - 120)),
                );
            }
        }
        if order_changed {
            lines = lines.child(
                div()
                    .pt(px(4.))
                    .text_size(px(12.))
                    .text_color(rgb(WARN()))
                    .whitespace_normal()
                    .child("同时按新顺序回写列表优先级（同步 modlist.txt）。"),
            );
        }
        let list = div()
            .id("pm-preview-list")
            .max_h(px(380.))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pr(px(6.))
            .child(lines);
        let panel = div()
            .w(px(720.))
            .max_w(relative(0.92))
            .rounded(px(m3::SHAPE_L))
            .border_1()
            .border_color(rgb(BORDER()))
            .bg(rgb(PANEL()))
            .shadow_md()
            .p(px(18.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .w(px(18.))
                            .h(px(18.))
                            .text_color(rgb(ACCENT_COLOR())),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .child(p.title.clone()),
                    ),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(self.action_button(
                        "pm-preview-cancel",
                        "取消",
                        false,
                        false,
                        false,
                        cx,
                        |this, _| this.pending = None,
                    ))
                    .child(self.action_button(
                        "pm-preview-confirm",
                        "✓ 确认执行",
                        true,
                        false,
                        false,
                        cx,
                        |this, _| this.confirm_pending(),
                    )),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(glass(SCRIM(), 0xA0))
                .occlude()
                .child(panel)
                .into_any_element(),
        )
    }
}
