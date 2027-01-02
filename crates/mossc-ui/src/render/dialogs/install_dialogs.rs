//! 安装相关对话框：FOMOD 向导、安装命名/冲突/进度、文件浏览器与下载信息。

use super::*;

impl MosscWindow {
/// FOMOD 安装向导：按步骤展示选择组与选项，主题化卡片式 UI（支持上一步/下一步/安装）。
    pub(crate) fn open_fomod_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.install_preview.clone() else {
            return;
        };
        let keep_offset = matches!(self.dialog, Some(ActiveDialog::InstallPreview));
        let prev_offset = self.dialog_offset;
        let step_count = data.steps.len();
        let step = self.fomod_step.min(step_count.saturating_sub(1));
        let view = cx.entity();
        let view_for_options = view.clone();
        let data_for_view = data.clone();
        self.set_dialog_and_open(
            ActiveDialog::InstallPreview,
            tr_static("FOMOD 安装向导"),
            tr_static("安装"),
            false,
            move |_w, _cx| {
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .max_h(px(520.))
                    .overflow_y_scrollbar();
                let target_name = data_for_view
                    .conflict_with
                    .clone()
                    .unwrap_or_else(|| data_for_view.install_name.clone());
                // 顶部模块信息
                col = col.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_semibold()
                                .text_color(rgb(TEXT()))
                                .child(format!("模块：{}", data_for_view.module_name)),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED()))
                                .child(format!(
                                    "{}：{}  →  目标模组：{} · 将安装 {} 个内容文件",
                                    if data_for_view.is_folder { "文件夹" } else { "归档" },
                                    data_for_view.archive_name,
                                    target_name,
                                    data_for_view.file_count
                                )),
                        ),
                );
                // 步骤进度条（步骤胶囊）
                if step_count > 0 {
                    let mut steps_row = div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_wrap()
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_semibold()
                                .text_color(rgb(ACCENT_COLOR()))
                                .child(format!("步骤 {} / {}", step + 1, step_count)),
                        );
                    for (i, s) in data_for_view.steps.iter().enumerate() {
                        let is_cur = i == step;
                        steps_row = steps_row.child(
                            div()
                                .px(px(9.))
                                .py(px(3.))
                                .rounded(px(m3::SHAPE_FULL))
                                .bg(if is_cur { rgb(ACCENT_COLOR()) } else { rgb(SURFACE_LOW()) })
                                .text_size(px(11.))
                                .font_medium()
                                .text_color(rgb(if is_cur { ON_PRIMARY() } else { MUTED() }))
                                .child(format!("{}. {}", i + 1, s.name)),
                        );
                    }
                    col = col.child(steps_row);
                }
                if let Some(step_data) = data_for_view.steps.get(step) {
                    for (gi, group) in step_data.groups.iter().enumerate() {
                        let mut card = div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .p(px(12.))
                            .rounded(px(m3::SHAPE_M))
                            .bg(rgb(SURFACE()))
                            .border_1()
                            .border_color(rgb(BORDER_SOFT()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .font_semibold()
                                            .text_color(rgb(TEXT()))
                                            .whitespace_normal()
                                            .child(group.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(8.))
                                            .py(px(2.))
                                            .rounded(px(m3::SHAPE_FULL))
                                            .bg(rgb(CYAN_BG()))
                                            .text_size(px(10.))
                                            .font_medium()
                                            .text_color(rgb(ON_TINT()))
                                            .child(group.rule.clone()),
                                    ),
                            );
                        for (pi, opt) in group.options.iter().enumerate() {
                            let selected = opt.selected;
                            let usable = opt.kind != "不可用";
                            let fixed = group.rule == "全部安装";
                            let clickable = usable && !fixed;
                            let v = view_for_options.clone();
                            let row = div()
                                .id(ElementId::Name(
                                    format!("install-option-{step}-{gi}-{pi}").into(),
                                ))
                                .test_support()
                                .aria_label(opt.name.clone())
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .px(px(10.))
                                .py(px(8.))
                                .rounded(px(m3::SHAPE_S))
                                .border_1()
                                .when(selected, |d| d.bg(rgb(CYAN_BG())).border_color(rgb(ACCENT_COLOR())))
                                .when(!selected, |d| d.bg(rgb(PANEL())).border_color(rgb(BORDER_SOFT())))
                                .when(clickable, |d| {
                                    d.cursor_pointer()
                                        .hover(|s| s.border_color(rgb(ACCENT_COLOR())))
                                })
                                .when(!usable, |d| d.opacity(0.5))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .size(px(18.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(if selected { ACCENT_COLOR() } else { OUTLINE() }))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(selected, |d| d.child(
                                            div()
                                                .size(px(9.))
                                                .rounded_full()
                                                .bg(rgb(ACCENT_COLOR())),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(
                                            div()
                                                .text_size(px(12.))
                                                .font_medium()
                                                .text_color(rgb(TEXT()))
                                                .whitespace_normal()
                                                .child(opt.name.clone()),
                                        )
                                        .when(!opt.description.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(rgb(MUTED()))
                                                    .whitespace_normal()
                                                    .child(opt.description.clone()),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.))
                                        .px(px(7.))
                                        .py(px(2.))
                                        .rounded(px(m3::SHAPE_FULL))
                                        .bg(if selected { rgb(ACCENT_COLOR()) } else { rgb(SURFACE_LOW()) })
                                        .text_color(rgb(if selected { ON_PRIMARY() } else { MUTED() }))
                                        .child(format!("{} · {} 项", opt.kind, opt.file_count)),
                                );
                            if clickable {
                                card = card.child(row.on_click(move |_, window, cx| {
                                    let v = v.clone();
                                    v.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::ToggleInstallOption {
                                                step,
                                                group: gi,
                                                plugin: pi,
                                            },
                                            window,
                                            cx,
                                        );
                                    });
                                }));
                            } else {
                                card = card.child(row);
                            }
                        }
                        col = col.child(card);
                    }
                } else {
                    col = col.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("该 FOMOD 没有可选步骤，将按默认选择安装。")),
                    );
                }
                col = col.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(MUTED()))
                        .whitespace_normal()
                        .child(tr_static("选项会按 FOMOD 条件即时重算最终文件；若模组列表已存在同名模组，点击“安装”后会询问 替换 / 覆盖 / 新增。")),
                );
                col.into_any_element()
            },
            Some(720.),
            window,
            cx,
        );
        if keep_offset {
            self.dialog_offset = prev_offset;
        }
        let is_last = step + 1 >= step_count;
        let prev_view = view.clone();
        let next_view = view.clone();
        let install_view = view.clone();
        let mut actions = Vec::new();
        if step > 0 {
            actions.push(DialogExtraAction {
                id: "fomod-prev",
                label: tr_static("上一步"),
                style: ExtraActionStyle::Outline,
                on_click: Rc::new(move |_, window, cx| {
                    let v = prev_view.clone();
                    v.update(cx, |this, cx| this.change_fomod_step(-1, window, cx));
                }),
            });
        }
        if is_last {
            actions.push(DialogExtraAction {
                id: "fomod-install",
                label: tr_static("安装"),
                style: ExtraActionStyle::Primary,
                on_click: Rc::new(move |_, window, cx| {
                    let v = install_view.clone();
                    v.update(cx, |this, cx| this.confirm_fomod_install(window, cx));
                }),
            });
        } else {
            actions.push(DialogExtraAction {
                id: "fomod-next",
                label: tr_static("下一步"),
                style: ExtraActionStyle::Primary,
                on_click: Rc::new(move |_, window, cx| {
                    let v = next_view.clone();
                    v.update(cx, |this, cx| this.change_fomod_step(1, window, cx));
                }),
            });
        }
        if let Some(dv) = self.dialog_view.as_mut() {
            dv.actions = actions;
        }
    }

    /// 为命名弹窗计算不冲突的默认模组名（同名冲突时自动尝试 `-2`、`-3`……）。
    fn available_install_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "InstalledMod" } else { base };
        let taken: Vec<String> = self
            .state
            .as_ref()
            .map(|s| {
                s.mods
                    .iter()
                    .filter(|m| !m.kind.is_separator() && m.kind != mossc_app::ModKind::Overwrite)
                    .map(|m| m.name.trim().to_ascii_lowercase())
                    .collect()
            })
            .unwrap_or_default();
        let is_taken = |name: &str| taken.iter().any(|n| n == &name.trim().to_ascii_lowercase());
        if !is_taken(base) {
            return base.to_owned();
        }
        for i in 2..=999 {
            let candidate = format!("{base}-{i}");
            if !is_taken(&candidate) {
                return candidate;
            }
        }
        format!("{base}-{}", std::process::id())
    }

    /// 安装命名弹窗：新增模组前确认/修改模组名称（默认取安装预览推导名）。
    pub(crate) fn open_install_name_dialog(
        &mut self,
        mode: InstallMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preview) = self.install_preview.clone() else {
            return;
        };
        let base_name = preview
            .conflict_with
            .clone()
            .unwrap_or_else(|| preview.install_name.clone());
        let default_name = if mode == InstallMode::New {
            self.available_install_name(&base_name)
        } else {
            base_name
        };
        self.inputs
            .mod_name
            .update(cx, |s, cx| s.set_value(default_name.as_str(), window, cx));
        let input = self.inputs.mod_name.clone();
        let conflict = preview.conflict_with.clone();
        let default_for_hint = default_name.clone();
        let source = if preview.is_folder {
            format!("文件夹：{}", preview.archive_name)
        } else {
            format!("封装包：{}", preview.archive_name)
        };
        self.set_dialog_and_open(
            ActiveDialog::InstallName { mode },
            tr_static("命名模组"),
            tr_static("安装"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .w_full()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .child("请输入安装后的模组名称"),
                    )
                    .child(
                        div()
                            .id("install-name-input")
                            .test_support()
                            .child(Input::new(&input).aria_label("模组名称")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(format!("安装来源：{source}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(if let Some(existing) = conflict.as_ref() {
                                format!(
                                    "同名模组“{existing}”已存在，已预填可用名称“{default_for_hint}”；如果输入模组列表中已有的名称，安装前会询问替换、覆盖或新增。"
                                )
                            } else {
                                format!(
                                    "非法字符（\\ / : * ? \" < > |）会自动替换为下划线；如果输入模组列表中已有的名称，安装前会询问替换、覆盖或新增。当前默认名称：{default_for_hint}。新模组会排到模组列表最下方（Overwrite 之前）。"
                                )
                            }),
                    )
                    .into_any_element()
            },
            Some(460.),
            window,
            cx,
        );
    }

    /// 同名模组冲突弹窗：只询问 替换 / 覆盖 / 新增 三种处理方式。
    pub(crate) fn open_install_conflict_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = self.install_preview.clone() else {
            return;
        };
        let existing = data
            .conflict_with
            .clone()
            .unwrap_or_else(|| data.install_name.clone());
        let view = cx.entity();
        let existing_for_view = existing.clone();
        let name_for_view = data.install_name.clone();
        self.set_dialog_and_open(
            ActiveDialog::InstallConflict,
            tr_static("模组已存在"),
            tr_static("新增"),
            false,
            move |_w, _cx| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .text_color(rgb(TEXT()))
                            .whitespace_normal()
                            .child(format!("模组列表已存在同名模组“{}”", existing_for_view)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(format!(
                                "安装来源：{}。请选择处理方式：",
                                name_for_view
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .p(px(12.))
                            .rounded(px(m3::SHAPE_M))
                            .bg(rgb(SURFACE()))
                            .border_1()
                            .border_color(rgb(BORDER_SOFT()))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .child(tr_static("替换：完整替代原模组，仅保留原备注与优先级位置")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .child(tr_static("覆盖：同位置文件覆盖，原模组其余内容保留")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .child(tr_static("新增：可为新模组命名（弹窗确认），并追加为新模组")),
                            ),
                    )
                    .into_any_element()
            },
            Some(520.),
            window,
            cx,
        );
        let mk = |id: &'static str,
                  label: &'static str,
                  style: ExtraActionStyle,
                  mode: InstallMode,
                  v: Entity<MosscWindow>| DialogExtraAction {
            id,
            label,
            style,
            on_click: Rc::new(move |_, window, cx| {
                let v = v.clone();
                v.update(cx, |this, cx| this.confirm_install_with_mode(mode, window, cx));
            }),
        };
        if let Some(dv) = self.dialog_view.as_mut() {
            dv.actions = vec![
                mk(
                    "install-replace",
                    tr_static("替换"),
                    ExtraActionStyle::Danger,
                    InstallMode::Replace,
                    view.clone(),
                ),
                mk(
                    "install-merge",
                    tr_static("覆盖"),
                    ExtraActionStyle::Primary,
                    InstallMode::Merge,
                    view.clone(),
                ),
                mk(
                    "install-new",
                    tr_static("新增"),
                    ExtraActionStyle::Outline,
                    InstallMode::New,
                    view,
                ),
            ];
        }
    }

    /// 普通（无 FOMOD）安装进度条弹窗：只有进度条与文件计数，无复杂信息与底部按钮。
    pub(crate) fn open_install_progress_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(progress) = self.install_progress.clone() else {
            return;
        };
        let keep_offset = matches!(self.dialog, Some(ActiveDialog::InstallProgress));
        let prev_offset = self.dialog_offset;
        let pct = if progress.percent.is_finite() {
            progress.percent.clamp(0.0, 100.0)
        } else {
            0.0
        };
        let bar_width = (500.0 * pct / 100.0).clamp(0.0, 500.0);
        self.set_dialog_and_open(
            ActiveDialog::InstallProgress,
            tr_static("正在安装"),
            tr_static("完成"),
            false,
            move |_w, _cx| {
                let mode_label = match progress.mode {
                    InstallMode::New => tr_static("新增"),
                    InstallMode::Replace => tr_static("替换"),
                    InstallMode::Merge => tr_static("覆盖"),
                };
                let detail = if progress.total > 0 {
                    format!(
                        "{} ｜ {}/{} 个文件 ｜ {:.0}%",
                        progress.stage, progress.done, progress.total, pct
                    )
                } else {
                    format!("{}…", progress.stage)
                };
                div()
                    .id("install-progress-dialog")
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(15.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(format!("正在安装“{}”", progress.name)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(m3::SHAPE_FULL))
                                    .bg(rgb(CYAN_BG()))
                                    .text_size(px(10.5))
                                    .font_medium()
                                    .text_color(rgb(ON_TINT()))
                                    .child(mode_label),
                            )
                            .when(progress.is_fomod, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded(px(m3::SHAPE_FULL))
                                        .bg(rgb(SURFACE_LOW()))
                                        .text_size(px(10.5))
                                        .text_color(rgb(MUTED()))
                                        .child("FOMOD"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("install-progress-bar")
                            .test_support()
                            .w_full()
                            .h(px(10.))
                            .rounded(px(m3::SHAPE_FULL))
                            .bg(rgb(SURFACE_LOW()))
                            .border_1()
                            .border_color(rgb(BORDER_SOFT()))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(px(if progress.total > 0 { bar_width.max(6.0) } else { 120.0 }))
                                    .rounded(px(m3::SHAPE_FULL))
                                    .bg(rgb(ACCENT_COLOR())),
                            ),
                    )
                    .child(
                        div()
                            .id("install-progress-detail")
                            .test_support()
                            .aria_label(detail.clone())
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED()))
                            .child(detail),
                    )
                    .into_any_element()
            },
            Some(560.),
            window,
            cx,
        );
        if let Some(dv) = self.dialog_view.as_mut() {
            dv.show_footer = false;
        }
        if keep_offset {
            self.dialog_offset = prev_offset;
        }
    }

    /// 通用长任务进度弹窗：删除模组、启动程序等后台阶段/百分比进度。
    pub(crate) fn open_task_progress_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(progress) = self.task_progress.clone() else {
            return;
        };
        let keep_offset = matches!(self.dialog, Some(ActiveDialog::TaskProgress));
        let prev_offset = self.dialog_offset;
        let pct = if progress.percent.is_finite() {
            progress.percent.clamp(0.0, 100.0)
        } else {
            0.0
        };
        let bar_width = (500.0 * pct / 100.0).clamp(0.0, 500.0);
        let dialog_title = match progress.kind {
            mossc_app::TaskProgressKind::Uninstall => tr_static("正在删除模组"),
            mossc_app::TaskProgressKind::Launch => tr_static("正在启动程序"),
        };
        self.set_dialog_and_open(
            ActiveDialog::TaskProgress,
            dialog_title,
            tr_static("完成"),
            false,
            move |_w, _cx| {
                let detail = if progress.total > 0 {
                    format!(
                        "{} ｜ {}/{} ｜ {:.0}%",
                        progress.stage, progress.done, progress.total, pct
                    )
                } else {
                    format!("{} ｜ {:.0}%", progress.stage, pct)
                };
                div()
                    .id("task-progress-dialog")
                    .test_support()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(15.))
                                    .font_semibold()
                                    .text_color(rgb(TEXT()))
                                    .truncate()
                                    .child(format!("{}“{}”", progress.title, progress.subject)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(m3::SHAPE_FULL))
                                    .bg(rgb(CYAN_BG()))
                                    .text_size(px(10.5))
                                    .font_medium()
                                    .text_color(rgb(ON_TINT()))
                                    .child(progress.badge.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("task-progress-bar")
                            .test_support()
                            .w_full()
                            .h(px(10.))
                            .rounded(px(m3::SHAPE_FULL))
                            .bg(rgb(SURFACE_LOW()))
                            .border_1()
                            .border_color(rgb(BORDER_SOFT()))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(px(bar_width.max(6.0)))
                                    .rounded(px(m3::SHAPE_FULL))
                                    .bg(rgb(ACCENT_COLOR())),
                            ),
                    )
                    .child(
                        div()
                            .id("task-progress-detail")
                            .test_support()
                            .aria_label(detail.clone())
                            .text_size(px(11.5))
                            .text_color(rgb(MUTED()))
                            .child(detail),
                    )
                    .into_any_element()
            },
            Some(560.),
            window,
            cx,
        );
        if let Some(dv) = self.dialog_view.as_mut() {
            dv.show_footer = false;
        }
        if keep_offset {
            self.dialog_offset = prev_offset;
        }
    }

    /// 应用内“资源管理器视角”选择弹窗（跟随管理器主题）：左侧快捷位置（桌面/下载/文档/磁盘），
    /// 右侧列出当前目录的文件夹与文件，底部按钮确认当前文件夹或选中文件。
    pub(crate) fn open_explorer_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = self.explorer_picker.clone() else {
            return;
        };
        let keep_offset = matches!(self.dialog, Some(ActiveDialog::ExplorerPicker));
        let prev_offset = self.dialog_offset;
        let (title, ok_text) = match data.purpose {
            PickerPurpose::InstallMod => (tr_static("选择 Mod 文件夹或 ZIP / 7Z / RAR"), tr_static("安装")),
            PickerPurpose::InstallPlugin => (tr_static("选择插件文件夹或 ZIP"), tr_static("安装此插件")),
            PickerPurpose::InstallTheme => (tr_static("选择主题文件"), tr_static("安装主题")),
            PickerPurpose::InstallLanguage => (tr_static("选择语言文件或 ZIP"), tr_static("安装语言")),
            PickerPurpose::PackBsa => (tr_static("选择要压缩为 BSA 的文件夹"), tr_static("压缩为 BSA")),
            PickerPurpose::InstanceDataDir => (tr_static("选择实例数据目录"), tr_static("使用此数据目录")),
            PickerPurpose::InstanceGameDir => (tr_static("选择游戏根目录"), tr_static("使用此游戏根目录")),
            PickerPurpose::Mo2Import => (tr_static("选择 MO2 根目录（含 mods 与 profiles）"), tr_static("导入为 MOSSC 实例")),
            PickerPurpose::ExecutableBinary => (tr_static("选择要添加的程序（.exe）"), tr_static("选择此程序")),
        };
        let purpose = data.purpose;
        let file_only = purpose.is_file();
        let allows_file = purpose.allows_file();
        let view = cx.entity();
        let selected_file = self.explorer_selected_file.clone();
        self.set_dialog_and_open(
            ActiveDialog::ExplorerPicker,
            title,
            ok_text,
            false,
            move |_w, _cx| {
                let current = data.current.clone();
                let parent = data.parent.clone();
                let entries = data.entries.clone();
                let places = data.places.clone();
                let allows_file = allows_file;
                let selected_file = selected_file.clone();
                let view_up = view.clone();
                let view_places = view.clone();
                let view_entries = view.clone();
                let mut top = div().flex().items_center().gap(px(6.)).w_full();
                if let Some(parent) = parent.clone() {
                    let v = view_up.clone();
                    top = top.child(
                        div()
                            .id("explorer-up")
                            .test_support()
                            .role(Role::Button)
                            .aria_label("上一级")
                            .flex_shrink_0()
                            .px(px(9.))
                            .py(px(6.))
                            .rounded(px(m3::SHAPE_FULL))
                            .border_1()
                            .border_color(rgb(BORDER_SOFT()))
                            .bg(rgb(PANEL()))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER())))
                            .text_size(px(11.5))
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .child(format!("⬆ {}", tr_static("上一级")))
                            .on_click(move |_, window, cx| {
                                let v = v.clone();
                                let p = parent.clone();
                                v.update(cx, |this, cx| this.navigate_explorer(p, window, cx));
                            }),
                    );
                }
                top = top.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(m3::SHAPE_S))
                        .bg(rgb(SURFACE_LOW()))
                        .border_1()
                        .border_color(rgb(BORDER_SOFT()))
                        .text_size(px(11.5))
                        .text_color(rgb(TEXT()))
                        .truncate()
                        .child(current.clone()),
                );

                let mut place_col = div()
                    .w(px(150.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(4.))
                            .text_size(px(10.5))
                            .font_medium()
                            .text_color(rgb(MUTED()))
                            .child(tr_static("快捷位置")),
                    );
                for (i, place) in places.iter().enumerate() {
                    let active = place.path.eq_ignore_ascii_case(&current);
                    let v = view_places.clone();
                    let p = place.path.clone();
                    place_col = place_col.child(
                        div()
                            .id(ElementId::Name(format!("explorer-place-{i}").into()))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(place.name.clone())
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .px(px(8.))
                            .py(px(6.))
                            .rounded(px(m3::SHAPE_S))
                            .when(active, |d| d.bg(rgb(CYAN_BG())))
                            .when(!active, |d| d.hover(|s| s.bg(rgb(HOVER()))))
                            .cursor_pointer()
                            .child(
                                Icon::new(IconName::FolderOpen)
                                    .w(px(14.))
                                    .h(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(ACCENT_COLOR())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .font_medium()
                                    .text_color(rgb(if active { ON_TINT() } else { TEXT() }))
                                    .truncate()
                                    .child(place.name.clone()),
                            )
                            .on_click(move |_, window, cx| {
                                let v = v.clone();
                                let p = p.clone();
                                v.update(cx, |this, cx| this.navigate_explorer(p, window, cx));
                            }),
                    );
                }

                let mut list = div()
                    .flex_1()
                    .min_w_0()
                    .h(px(360.))
                    .rounded(px(m3::SHAPE_M))
                    .border_1()
                    .border_color(rgb(BORDER_SOFT()))
                    .bg(rgb(PANEL()))
                    .overflow_y_scrollbar()
                    .p(px(4.));
                if entries.is_empty() {
                    list = list.child(
                        div()
                            .w_full()
                            .h(px(320.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("此文件夹为空")),
                    );
                }
                for (i, entry) in entries.iter().enumerate() {
                    let is_dir = entry.is_dir;
                    let entry_path = entry.path.clone();
                    let size_text = if is_dir {
                        String::new()
                    } else if entry.size >= 1024 * 1024 {
                        format!("{:.1} MB", entry.size as f64 / (1024.0 * 1024.0))
                    } else if entry.size >= 1024 {
                        format!("{:.1} KB", entry.size as f64 / 1024.0)
                    } else {
                        format!("{} B", entry.size)
                    };
                    let selectable = is_dir || (allows_file && purpose.accepts_file_name(&entry.name));
                    let is_selected = !is_dir && selected_file.as_deref() == Some(entry.path.as_str());
                    let v = view_entries.clone();
                    let row = div()
                        .id(ElementId::Name(format!("explorer-entry-{i}").into()))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(entry.name.clone())
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .px(px(9.))
                        .py(px(6.))
                        .rounded(px(m3::SHAPE_S))
                        .when(is_selected, |d| d.bg(rgb(CYAN_BG())))
                        .when(selectable && !is_selected, |d| {
                            d.hover(|s| s.bg(rgb(HOVER()))).cursor_pointer()
                        })
                        .when(!selectable, |d| d.opacity(0.52))
                        .when(is_dir, |d| d.child(
                            Icon::new(IconName::FolderOpen)
                                .w(px(16.))
                                .h(px(16.))
                                .flex_shrink_0()
                                .text_color(rgb(ACCENT_COLOR())),
                        ))
                        .when(!is_dir, |d| d.child(
                            Icon::new(IconName::FileText)
                                .w(px(16.))
                                .h(px(16.))
                                .flex_shrink_0()
                                .text_color(rgb(if is_selected { ACCENT_COLOR() } else { MUTED() })),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .font_medium()
                                .text_color(rgb(if is_dir { TEXT() } else if is_selected { ON_TINT() } else { TEXT() }))
                                .truncate()
                                .child(entry.name.clone()),
                        )
                        .when(!is_dir, |d| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(rgb(MUTED()))
                                    .child(size_text),
                            )
                        })
                        .when(is_dir, |d| d.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(14.))
                                .text_color(rgb(MUTED()))
                                .child("›"),
                        ));
                    if selectable {
                        list = list.child(row.on_click(move |_, window, cx| {
                            let v = v.clone();
                            let p = entry_path.clone();
                            v.update(cx, |this, cx| {
                                if is_dir {
                                    this.navigate_explorer(p, window, cx);
                                } else {
                                    this.select_explorer_file(p, window, cx);
                                }
                            });
                        }));
                    } else {
                        list = list.child(row);
                    }
                }

                let hint = if file_only {
                    match selected_file.as_deref() {
                        Some(f) => format!("已选择文件：{f}"),
                        None => tr_static("点击列表中的文件将其选中，然后点击右下角按钮安装。").to_owned(),
                    }
                } else if allows_file {
                    match selected_file.as_deref() {
                        Some(f) => format!("已选择压缩包：{f}"),
                        None => tr_static("点击列表中的 .zip / .7z / .rar 压缩包安装，或进入 Mod/插件文件夹后点击右下角按钮选择当前文件夹。").to_owned(),
                    }
                } else {
                    tr_static("进入包含内容的文件夹后，点击右下角按钮确认选择。").to_owned()
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .w_full()
                    .child(top)
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .child(place_col)
                            .child(list),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED()))
                            .truncate()
                            .child(hint),
                    )
                    .into_any_element()
            },
            Some(820.),
            window,
            cx,
        );
        if keep_offset {
            self.dialog_offset = prev_offset;
        }
    }

    pub(crate) fn open_download_info_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(data) = self.download_info.clone() else {
            return;
        };
        self.set_info_dialog(
            ActiveDialog::DownloadInfo,
            tr_static("下载项信息"),
            move |_w, _cx| {
                let meta = &data.meta;
                let mut rows: Vec<(String, String)> = vec![
                    ("名称".into(), data.name.clone()),
                    ("路径".into(), data.path.clone()),
                    (
                        "类型".into(),
                        if data.is_dir {
                            "文件夹".into()
                        } else if data.is_zip {
                            "压缩包（ZIP / 7Z / RAR，可安装）".into()
                        } else {
                            "文件（暂不支持安装）".into()
                        },
                    ),
                    ("大小".into(), human_size(data.size)),
                ];
                if let Some(m) = &data.modified {
                    rows.push(("修改时间".into(), m.clone()));
                }
                rows.push(("模组名称".into(), meta.mod_name.clone().unwrap_or_else(|| "—".into())));
                rows.push(("模组 ID".into(), meta.mod_id.clone().unwrap_or_else(|| "—".into())));
                rows.push(("作者".into(), meta.author.clone().unwrap_or_else(|| "—".into())));
                rows.push(("版本".into(), meta.version.clone().unwrap_or_else(|| "—".into())));
                rows.push(("来源网页".into(), meta.source_url().unwrap_or_else(|| "未记录".into())));
                rows.push((
                    "已安装模组".into(),
                    data.installed_mod.clone().unwrap_or_else(|| "尚未安装".into()),
                ));
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .max_h(px(460.))
                    .overflow_y_scrollbar();
                for (k, v) in rows {
                    col = col.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .w_full()
                            .child(
                                div()
                                    .w(px(88.))
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(rgb(MUTED()))
                                    .child(k),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(rgb(TEXT()))
                                    .whitespace_normal()
                                    .child(v),
                            ),
                    );
                }
                col.into_any_element()
            },
            Some(620.),
            window,
            cx,
        );
    }
}
