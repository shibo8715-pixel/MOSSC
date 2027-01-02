//! 警告通知浮层：按类别展示健康检查问题与其他警告，并支持逐条忽略/恢复。

use super::*;

fn check_category_label(category: mossc_app::CheckCategory) -> &'static str {
    match category {
        mossc_app::CheckCategory::MissingPrerequisite => tr_static("缺失前置模组"),
        mossc_app::CheckCategory::MissingMaster => tr_static("缺失 Master"),
        mossc_app::CheckCategory::MissingPlugin => tr_static("缺失插件文件"),
        mossc_app::CheckCategory::LoadOrder => tr_static("排序异常"),
        mossc_app::CheckCategory::HeaderError => tr_static("插件文件头异常"),
        mossc_app::CheckCategory::DirtyPlugin => tr_static("脏插件"),
        mossc_app::CheckCategory::GameVersion => tr_static("游戏版本不匹配"),
    }
}
pub(super) struct PanelParts {
    pub children: Vec<AnyElement>,
}

impl PanelParts {
    fn child<E: IntoElement>(mut self, child: E) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

pub(super) fn warnings_dropdown_children(
    state: Option<&mossc_app::AppState>,
    cx: &mut Context<MosscWindow>,
) -> Vec<AnyElement> {
    let mut panel = PanelParts { children: Vec::new() };
                let (health, warnings, ignored) = state
                    .map(|s| (s.health.clone(), s.warnings.clone(), s.ignored_warnings.clone()))
                    .unwrap_or_default();
                let ignored_health: Vec<mossc_app::CheckIssue> = health
                    .issues()
                    .filter(|issue| {
                        let key = mossc_app::health_warning_key(issue);
                        ignored.iter().any(|k| k == &key)
                    })
                    .cloned()
                    .collect();
                let ignored_other: Vec<String> = warnings
                    .iter()
                    .filter(|text| {
                        let key = mossc_app::other_warning_key(text);
                        ignored.iter().any(|k| k == &key)
                    })
                    .cloned()
                    .collect();
                let total = health.issues().count().saturating_sub(ignored_health.len())
                    + warnings.len().saturating_sub(ignored_other.len());
                let ignored_total = ignored_health.len() + ignored_other.len();
                let heading = format!("{}（{}）", tr_static("警告通知"), total);
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .id("warnings-title")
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
                                .child(tr_static("汇总依赖与前置检查、缺失 Master、排序异常与其他警告；可逐条忽略或恢复")),
                        ),
                );
                if total == 0 {
                    let empty_text = if ignored_total > 0 {
                        format!("当前没有待处理的警告（已忽略 {ignored_total} 条，可在下方恢复）")
                    } else {
                        tr_static("未发现依赖、缺失或排序问题").to_owned()
                    };
                    panel = panel.child(
                        div()
                            .id("warnings-empty")
                            .test_support()
                            .aria_label(empty_text.clone())
                            .px(px(12.))
                            .py(px(12.))
                            .text_size(px(m3::TYPE_BODY_M))
                            .text_color(rgb(MUTED()))
                            .child(empty_text),
                    );
                }
                let mut issue_ix = 0usize;
                for (gi, group) in health.groups.iter().enumerate() {
                    let visible: Vec<&mossc_app::CheckIssue> = group
                        .issues
                        .iter()
                        .filter(|issue| {
                            let key = mossc_app::health_warning_key(issue);
                            !ignored.iter().any(|k| k == &key)
                        })
                        .collect();
                    if visible.is_empty() {
                        continue;
                    }
                    let group_label =
                        format!("{}（{}）", check_category_label(group.category), visible.len());
                    panel = panel.child(
                        div()
                            .id(ElementId::Name(format!("warning-group-{gi}").into()))
                            .test_support()
                            .aria_label(group_label.clone())
                            .px(px(12.))
                            .pt(px(10.))
                            .pb(px(4.))
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_semibold()
                            .text_color(rgb(WARN()))
                            .child(group_label),
                    );
                    for issue in visible {
                        let ignore_key = mossc_app::health_warning_key(issue);
                        panel = panel.child(
                            div()
                                .id(ElementId::Name(format!("warning-issue-{issue_ix}").into()))
                                .test_support()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .mx(px(8.))
                                .my(px(2.))
                                .px(px(8.))
                                .py(px(7.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(ORANGE_BG(), 0xD8))
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .w(px(16.))
                                        .h(px(16.))
                                        .flex_shrink_0()
                                        .text_color(rgb(WARN())),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .child(
                                            div()
                                                .id(ElementId::Name(
                                                    format!("warning-issue-{issue_ix}-title").into(),
                                                ))
                                                .test_support()
                                                .aria_label(issue.title.clone())
                                                .text_size(px(m3::TYPE_BODY_S))
                                                .font_medium()
                                                .text_color(rgb(WARN()))
                                                .child(issue.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .id(ElementId::Name(
                                                    format!("warning-issue-{issue_ix}-detail").into(),
                                                ))
                                                .test_support()
                                                .aria_label(issue.detail.clone())
                                                .text_size(px(m3::TYPE_BODY_S))
                                                .text_color(rgb(MUTED()))
                                                .child(issue.detail.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("warning-ignore-{issue_ix}").into()))
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label("忽略")
                                        .px(px(8.))
                                        .py(px(3.))
                                        .rounded(px(m3::SHAPE_FULL))
                                        .border_1()
                                        .border_color(glass(BORDER_SOFT(), 0xCC))
                                        .cursor_pointer()
                                        .text_size(px(m3::TYPE_LABEL_S))
                                        .text_color(rgb(MUTED()))
                                        .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                                        .child(tr_static("忽略"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                AppCommand::SetWarningIgnored {
                                                    key: ignore_key.clone(),
                                                    ignored: true,
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        );
                        issue_ix += 1;
                    }
                }
                let visible_other: Vec<String> = warnings
                    .iter()
                    .filter(|text| {
                        let key = mossc_app::other_warning_key(text);
                        !ignored.iter().any(|k| k == &key)
                    })
                    .cloned()
                    .collect();
                if !visible_other.is_empty() {
                    let other_label = format!("{}（{}）", tr_static("其他警告"), visible_other.len());
                    panel = panel.child(
                        div()
                            .id("warning-other-title")
                            .test_support()
                            .aria_label(other_label.clone())
                            .px(px(12.))
                            .pt(px(10.))
                            .pb(px(4.))
                            .text_size(px(m3::TYPE_LABEL_S))
                            .font_semibold()
                            .text_color(rgb(MUTED()))
                            .child(other_label),
                    );
                    for (ix, w) in visible_other.iter().enumerate() {
                        let ignore_key = mossc_app::other_warning_key(w);
                        panel = panel.child(
                            div()
                                .id(ElementId::Name(format!("warning-row-{ix}").into()))
                                .test_support()
                                .aria_label(w.clone())
                                .flex()
                                .items_start()
                                .gap(px(10.))
                                .mx(px(8.))
                                .my(px(2.))
                                .px(px(8.))
                                .py(px(7.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(BORDER_SOFT(), 0x66))
                                .child(
                                    Icon::new(IconName::TriangleAlert)
                                        .w(px(15.))
                                        .h(px(15.))
                                        .flex_shrink_0()
                                        .text_color(rgb(MUTED())),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_size(px(m3::TYPE_BODY_S))
                                        .text_color(rgb(TEXT()))
                                        .child(w.clone()),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("warning-other-ignore-{ix}").into()))
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label("忽略")
                                        .px(px(8.))
                                        .py(px(3.))
                                        .rounded(px(m3::SHAPE_FULL))
                                        .border_1()
                                        .border_color(glass(BORDER_SOFT(), 0xCC))
                                        .cursor_pointer()
                                        .text_size(px(m3::TYPE_LABEL_S))
                                        .text_color(rgb(MUTED()))
                                        .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                                        .child(tr_static("忽略"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                AppCommand::SetWarningIgnored {
                                                    key: ignore_key.clone(),
                                                    ignored: true,
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        );
                    }
                }
                if ignored_total > 0 {
                    let ignored_label = format!("{}（{}）", tr_static("已忽略"), ignored_total);
                    panel = panel.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .px(px(12.))
                            .pt(px(12.))
                            .pb(px(4.))
                            .child(
                                div()
                                    .id("warnings-ignored-title")
                                    .test_support()
                                    .aria_label(ignored_label.clone())
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .font_semibold()
                                    .text_color(rgb(MUTED()))
                                    .child(ignored_label),
                            )
                            .child(
                                div()
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .text_color(rgb(MUTED()))
                                    .child(tr_static("不再计数，也不影响检查结果")),
                            ),
                    );
                    let mut restore_ix = 0usize;
                    for issue in &ignored_health {
                        let restore_key = mossc_app::health_warning_key(issue);
                        panel = panel.child(
                            div()
                                .id(ElementId::Name(format!("warning-ignored-{restore_ix}").into()))
                                .test_support()
                                .aria_label(issue.title.clone())
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .mx(px(8.))
                                .my(px(2.))
                                .px(px(8.))
                                .py(px(6.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(BORDER_SOFT(), 0x55))
                                .opacity(0.78)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_size(px(m3::TYPE_BODY_S))
                                                .text_color(rgb(MUTED()))
                                                .child(issue.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(m3::TYPE_LABEL_S))
                                                .text_color(rgb(MUTED()))
                                                .child(issue.detail.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("warning-restore-{restore_ix}").into()))
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label("恢复")
                                        .px(px(8.))
                                        .py(px(3.))
                                        .rounded(px(m3::SHAPE_FULL))
                                        .border_1()
                                        .border_color(glass(BORDER_SOFT(), 0xCC))
                                        .cursor_pointer()
                                        .text_size(px(m3::TYPE_LABEL_S))
                                        .text_color(rgb(TEXT()))
                                        .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                                        .child(tr_static("恢复"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                AppCommand::SetWarningIgnored {
                                                    key: restore_key.clone(),
                                                    ignored: false,
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        );
                        restore_ix += 1;
                    }
                    for w in &ignored_other {
                        let restore_key = mossc_app::other_warning_key(w);
                        panel = panel.child(
                            div()
                                .id(ElementId::Name(format!("warning-ignored-{restore_ix}").into()))
                                .test_support()
                                .aria_label(w.clone())
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .mx(px(8.))
                                .my(px(2.))
                                .px(px(8.))
                                .py(px(6.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(BORDER_SOFT(), 0x55))
                                .opacity(0.78)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_size(px(m3::TYPE_BODY_S))
                                        .text_color(rgb(MUTED()))
                                        .child(w.clone()),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("warning-restore-{restore_ix}").into()))
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label("恢复")
                                        .px(px(8.))
                                        .py(px(3.))
                                        .rounded(px(m3::SHAPE_FULL))
                                        .border_1()
                                        .border_color(glass(BORDER_SOFT(), 0xCC))
                                        .cursor_pointer()
                                        .text_size(px(m3::TYPE_LABEL_S))
                                        .text_color(rgb(TEXT()))
                                        .hover(|s| s.bg(glass(HOVER(), 0xB8)))
                                        .child(tr_static("恢复"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                AppCommand::SetWarningIgnored {
                                                    key: restore_key.clone(),
                                                    ignored: false,
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        );
                        restore_ix += 1;
                    }
                }
    panel.children
}
