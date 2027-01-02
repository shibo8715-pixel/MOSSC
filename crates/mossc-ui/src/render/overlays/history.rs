//! 顶栏“操作记录”历史列表浮层：逐条展示操作、状态、阻塞原因与撤回/前进按钮。

use super::*;

pub(super) fn history_dropdown_children(
    entries: Vec<mossc_app::HistoryEntryView>,
    cx: &mut Context<MosscWindow>,
) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = Vec::new();
    let heading = format!("{}（{}/20）", tr_static("操作记录"), entries.len());
    out.push(
        div()
            .px(px(12.))
            .py(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .id("history-title")
                    .test_support()
                    .aria_label(heading.clone())
                    .text_size(px(m3::TYPE_TITLE_M))
                    .font_semibold()
                    .text_color(rgb(TEXT()))
                    .child(heading),
            )
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(MUTED()))
                    .child(tr_static(
                        "可任选一步撤回或前进；部分步骤被后续操作影响时会提示先处理后续步骤",
                    )),
            )
            .into_any_element(),
    );
    if entries.is_empty() {
        out.push(
            div()
                .id("history-empty")
                .test_support()
                .px(px(12.))
                .py(px(12.))
                .text_size(px(m3::TYPE_BODY_M))
                .text_color(rgb(MUTED()))
                .child(tr_static("暂无可撤回或前进的操作"))
                .into_any_element(),
        );
    }
    for entry in entries.into_iter().rev() {
        let id = entry.id;
        let label = entry.label.clone();
        let state_text = match entry.state {
            mossc_app::HistoryEntryState::Applied => tr_static("已生效"),
            mossc_app::HistoryEntryState::Undone => tr_static("已撤回"),
            mossc_app::HistoryEntryState::Blocked => tr_static("不可撤回"),
        };
        let detail = entry.blocked_reason.clone();
        let action_text = match entry.state {
            mossc_app::HistoryEntryState::Applied => Some(tr_static("撤回")),
            mossc_app::HistoryEntryState::Undone => Some(tr_static("前进")),
            mossc_app::HistoryEntryState::Blocked => None,
        };
        let row_state = entry.state;
        let mut row = div()
            .id(ElementId::Name(format!("history-entry-{id}").into()))
            .test_support()
            .aria_label(format!("{label}（{state_text}）"))
            .flex()
            .items_center()
            .gap(px(8.))
            .mx(px(8.))
            .my(px(2.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(m3::SHAPE_M))
            .when(
                row_state == mossc_app::HistoryEntryState::Undone,
                |d| d.opacity(0.72),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(TEXT()))
                            .truncate()
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(match &detail {
                                Some(reason) => format!("{state_text} · {reason}"),
                                None => state_text.to_owned(),
                            }),
                    ),
            );
        if let Some(text) = action_text {
            let undo_action = row_state == mossc_app::HistoryEntryState::Applied;
            row = row.child(
                div()
                    .id(ElementId::Name(format!("history-action-{id}").into()))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(text)
                    .px(px(9.))
                    .py(px(3.))
                    .rounded(px(m3::SHAPE_FULL))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0xCC))
                    .cursor_pointer()
                    .text_size(px(m3::TYPE_LABEL_S))
                    .text_color(rgb(TEXT()))
                    .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_dropdown = None;
                        this.dispatch(
                            if undo_action {
                                AppCommand::UndoHistoryEntry(id)
                            } else {
                                AppCommand::RedoHistoryEntry(id)
                            },
                            window,
                            cx,
                        );
                        cx.notify();
                    })),
            );
        }
        out.push(row.into_any_element());
    }
    out
}
