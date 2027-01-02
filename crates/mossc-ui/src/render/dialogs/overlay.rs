//! 模态对话框遮罩层与通用确认框：统一渲染对话框卡片/标题栏拖动/底部按钮，并提供 open_confirm / open_launch_confirm / confirm_spec。

use super::*;

impl MosscWindow {
    /// 渲染自定义居中模态窗口：遮罩层覆盖整个窗口，标题栏按住可拖动，
    /// 所有居中弹窗（设置、模组信息、安装预览、新建/重命名/编辑、确认框等）共用此实现。
    pub(crate) fn render_dialog_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.dialog.is_none() {
            return None;
        }
        let dialog_anim_key = self
            .dialog
            .as_ref()
            .map(ActiveDialog::animation_key)
            .unwrap_or("dialog");
        let view = self.dialog_view.clone()?;
        let (dx, dy) = self.dialog_offset;
        let panel_width = view.width.unwrap_or(560.).min(960.);
        let title = view.title;

        let drag_handle = div()
            .id("dialog-drag-handle")
            .test_support()
            .role(Role::Button)
            .aria_label("按住拖动窗口")
            .flex_1()
            .min_w_0()
            .h(px(48.))
            .flex()
            .items_center()
            .gap(px(8.))
            .cursor_move()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    let (bx, by) = this.dialog_offset;
                    this.dialog_drag = Some(DialogDrag {
                        start_x: px_f32(ev.position.x),
                        start_y: px_f32(ev.position.y),
                        base_x: bx,
                        base_y: by,
                    });
                    cx.notify();
                }),
            )
            .child(
                Icon::new(IconName::GripVertical)
                    .w(px(16.))
                    .h(px(16.))
                    .text_color(rgb(MUTED())),
            )
            .child(
                div()
                    .w(px(3.))
                    .h(px(16.))
                    .rounded_full()
                    .bg(rgb(ACCENT_COLOR())),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_semibold()
                    .line_height(px(24.))
                    .text_color(rgb(TEXT()))
                    .whitespace_nowrap()
                    .child(title),
            );

        let cancel = Self::dialog_cancel_handler(cx.entity());
        let close = Self::dialog_cancel_handler(cx.entity());
        let ok = Self::dialog_ok_handler(cx.entity());
        let close_btn = div()
            .id("dialog-close")
            .test_support()
            .role(Role::Button)
            .aria_label("关闭")
            .size(px(28.))
            .flex_shrink_0()
            .rounded(px(m3::SHAPE_FULL))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(glass(HOVER(), 0xB0)))
            .child(
                Icon::new(IconName::X)
                    .w(px(16.))
                    .h(px(16.))
                    .text_color(rgb(MUTED())),
            )
            .on_click(move |ev, window, cx| close(ev, window, cx));

        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(48.))
            .pl(px(16.))
            .pr(px(10.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(glass(SURFACE_LOW(), 0x8C), 0.),
                linear_color_stop(glass(PANE(), 0x36), 1.),
            ))
            .border_b_1()
            .border_color(glass(BORDER_SOFT(), 0x99))
            .child(drag_handle)
            .child(close_btn);

        let body = (view.content)(window, cx);
        let mut footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .bg(glass(SURFACE_LOW(), 0x66))
            .border_t_1()
            .border_color(glass(BORDER_SOFT(), 0x99))
            .when(view.show_cancel, |d| {
                let cancel_fn = cancel;
                d.child(
                    Button::new("cancel")
                        .outline()
                        .rounded(px(m3::SHAPE_FULL))
                        .label(tr_static("取消"))
                        .on_click(move |ev, window, cx| cancel_fn(ev, window, cx)),
                )
            });
        if view.actions.is_empty() {
            footer = footer.child(
                Button::new("ok")
                    .when(view.danger, |b| b.danger())
                    .when(!view.danger, |b| b.primary())
                    .rounded(px(m3::SHAPE_FULL))
                    .label(view.ok_text)
                    .on_click(move |ev, window, cx| {
                        ok(ev, window, cx);
                    }),
            );
        } else {
            for action in &view.actions {
                let on_click = action.on_click.clone();
                let style = action.style;
                let mut btn = Button::new(action.id)
                    .rounded(px(m3::SHAPE_FULL))
                    .label(action.label);
                btn = match style {
                    ExtraActionStyle::Primary => btn.primary(),
                    ExtraActionStyle::Danger => btn.danger(),
                    ExtraActionStyle::Outline => btn.outline(),
                };
                footer = footer.child(btn.on_click(move |ev, window, cx| on_click(ev, window, cx)));
            }
        }

        let fitted_w = dialog_panel_width(self.last_window_width, panel_width, 960.);
        let fitted_h = dialog_max_height(self.last_window_height);
        // 弹窗固定三层：标题栏（可拖动）/ 可滚动内容区 / 固定页脚。
        // 只滚动内容区，避免小窗口或高 DPI 下把标题栏与确认按钮一起滚出可视范围。
        let body_scroll = div()
            .size_full()
            .overflow_y_scrollbar()
            .when(view.padded, |d| d.px(px(18.)).pt(px(14.)).pb(px(14.)))
            .when(!view.padded, |d| d.pb(px(14.)))
            .child(body);
        let panel = div()
            .id("dialog-panel")
            .test_support()
            .relative()
            .left(px(dx))
            .top(px(dy))
            .w(px(fitted_w))
            .max_w(px(960.))
            .max_h(px(fitted_h))
            .flex()
            .flex_col()
            .rounded(px(m3::SHAPE_L))
            .overflow_hidden()
            .border_1()
            .border_color(glass(ACCENT_COLOR(), 0x4D))
            .bg(glass(PANEL(), 0xF5))
            .shadow_md()
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(18.))
                    .right(px(18.))
                    .h(px(1.))
                    .rounded_full()
                    .bg(glass(GLASS_HI(), 0xE6)),
            )
            .child(
                div()
                    .id("dialog-header")
                    .test_support()
                    .flex_none()
                    .w_full()
                    .child(header),
            )
            .child(
                div()
                    .id("dialog-body")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body_scroll),
            )
            .when(view.show_footer, |d| {
                d.child(
                    div()
                        .id("dialog-footer")
                        .test_support()
                        .flex_none()
                        .w_full()
                        .child(footer),
                )
            });

        Some(
            div()
                .id("dialog-backdrop")
                .test_support()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, window, cx| {
                        // 阻止事件继续冒泡到主窗口根节点（避免点击弹窗内部时误触发窗口拖拽）。
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                    if let Some(drag) = this.dialog_drag {
                        let raw_x = drag.base_x + (px_f32(ev.position.x) - drag.start_x);
                        let raw_y = drag.base_y + (px_f32(ev.position.y) - drag.start_y);
                        // 水平方向始终把整个弹窗约束在窗口内（留 12px 安全边距），避免拖到边缘后
                        // 底部按钮被裁掉无法点击；垂直方向至少保留标题栏可见。
                        let max_x =
                            ((this.last_window_width - dialog_panel_width(
                                this.last_window_width,
                                panel_width,
                                960.,
                            )) / 2.
                                - 12.)
                                .max(0.);
                        let max_y =
                            ((this.last_window_height + 680.) / 2. - 90.).max(90.);
                        this.dialog_offset = (
                            raw_x.clamp(-max_x, max_x),
                            raw_y.clamp(-max_y, max_y),
                        );
                        cx.stop_propagation();
                        let _ = window;
                        cx.notify();
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        if this.dialog_drag.take().is_some() {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(glass(SCRIM(), 0x66))
                        .with_animation(
                            "dialog-scrim-in",
                            motion(m3::DUR_OVERLAY),
                            |el, t| el.opacity(t),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(panel)
                        .with_animation(
                            ElementId::Name(
                                format!("dialog-in-{dialog_anim_key}").into(),
                            ),
                            motion(m3::DUR_CONTENT),
                            |el, t| el.opacity(t),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn set_dialog_and_open(
        &mut self,
        dialog: ActiveDialog,
        title: &'static str,
        ok_text: &'static str,
        danger: bool,
        content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
        width: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog = Some(dialog);
        self.dialog_offset = (0., 0.);
        self.dialog_drag = None;
        self.dialog_view = Some(DialogView {
            title,
            ok_text,
            danger,
            show_cancel: true,
            show_footer: true,
            padded: true,
            width,
            actions: Vec::new(),
            content: Rc::new(content),
        });
        let _ = window;
        cx.notify();
    }

    pub(crate) fn open_confirm(
        &mut self,
        action: PendingAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, message, ok_text, danger) = self.confirm_spec(&action);
        self.set_dialog_and_open(
            ActiveDialog::Confirm(action),
            tr_static(title),
            tr_static(ok_text),
            danger,
            move |_w, _cx| {
                div()
                    .text_sm()
                    .text_color(rgb(MUTED()))
                    .child(message.clone())
                    .into_any_element()
            },
            None,
            window,
            cx,
        );
    }

    pub(super) fn confirm_spec(&self, action: &PendingAction) -> (&'static str, String, &'static str, bool) {
        match action {
            PendingAction::CleanOverwrite => (
                "清理数据",
                "将清空 Overwrite 文件夹内的全部数据（保留文件夹本身）。此操作不可撤销。"
                    .to_owned(),
                "清理",
                true,
            ),
            PendingAction::UninstallMod(id) => {
                let name = self
                    .state
                    .as_ref()
                    .and_then(|s| s.mods.iter().find(|m| m.id == *id))
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| format!("#{id}"));
                (
                    "移除模组",
                    format!("将把模组「{name}」的目录直接移入系统回收站，并从 modlist.txt 移除该行。"),
                    "移除",
                    true,
                )
            }
            PendingAction::UninstallMods(ids) => (
                "批量移除模组",
                format!(
                    "将所选 {} 个模组的目录直接移入系统回收站，并从 modlist.txt 移除对应行。",
                    ids.len()
                ),
                "移除",
                true,
            ),
            PendingAction::DeleteDownload(name) => (
                "删除下载",
                format!("将永久删除下载项「{name}」（文件或文件夹），此操作不可撤销。"),
                "删除",
                true,
            ),
            PendingAction::RestoreSaveBackup(name) => (
                "还原存档备份",
                format!("从备份「{name}」还原当前 profile 的存档？还原前会自动再备份当前存档。"),
                "还原",
                true,
            ),
            PendingAction::DeleteSave(name) => (
                "删除存档",
                format!("将删除当前 profile 的存档「{name}」及其同名 .skse 伴生文件（若存在）。此操作不可撤销。"),
                "删除",
                true,
            ),
                        PendingAction::ExtractBsa(path) => {
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path.as_str());
                let stem = std::path::Path::new(path)
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("archive");
                (
                    "解压 BSA",
                    format!("将「{name}」解压到 Overwrite/{stem} 文件夹（保留归档内相对路径，使用独立同名文件夹避免覆盖其他文件）？"),
                    "解压",
                    false,
                )
            }
            PendingAction::PackBsa(path) => {
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path.as_str());
                (
                    "压缩为 BSA",
                    format!("将文件夹「{name}」压缩为 {name}.bsa 并写入 Overwrite 根目录？"),
                    "压缩为 BSA",
                    false,
                )
            }
            PendingAction::DeleteInstance(path) => {
                let name = std::path::Path::new(path)
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("所选实例");
                (
                    "删除实例",
                    format!("将移除数据根 instance 下的实例「{name}」（MOSSC.ini 与 game-config 实例配置；数据根中的 mods/profiles/存档不受影响）？"),
                    "删除实例",
                    true,
                )
            }
            PendingAction::ImportMo2Thorough { source } => (
                "彻底导入 MO2 数据",
                format!(
                    "将先把 MO2 数据根目录「{source}」中的数据复制到数据根目录 Mossc Mod，并把 C 盘的游戏实例配置复制到 instance 文件夹；复制成功后删除原 MO2 数据和 C 盘游戏数据，删除后无法恢复。确定继续？"
                ),
                "彻底导入并删除原数据",
                true,
            ),
            PendingAction::RemoveExecutable { title, .. } => (
                "卸载程序",
                format!(
                    "将程序「{title}」从当前实例的可执行程序列表中移除（仅修改 MOSSC.ini，不会删除磁盘上的程序文件）。"
                ),
                "卸载程序",
                true,
            ),
        }
    }

    pub(crate) fn open_launch_confirm(
        &mut self,
        preview: LaunchPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = preview.title.clone();
        let content_preview = preview.clone();
        self.set_dialog_and_open(
            ActiveDialog::LaunchConfirm(preview),
            tr_static("确认启动"),
            tr_static("确认启动"),
            false,
            move |_w, _cx| {
                let p = &content_preview;
                let mut col = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .child(div().text_sm().font_semibold().child(format!("程序：{}", p.title)))
                    .child(Self::kv("程序路径", if p.binary.is_empty() { "（空）" } else { p.binary.as_str() }))
                    .child(Self::kv("启动参数", if p.arguments.is_empty() { "（空）" } else { p.arguments.as_str() }))
                    .child(Self::kv(
                        "工作目录",
                        if p.working_directory.is_empty() { "（默认）" } else { p.working_directory.as_str() },
                    ))
                    .child(Self::kv(
                        "映射数量",
                        &format!("目录 {} 个 ｜ 文件 {} 个", p.dir_mapping_count, p.file_mapping_count),
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .child("确认后才会创建 USVFS 会话并启动进程；取消不会加载 USVFS、不会生成日志。"),
                    );
                if !p.warnings.is_empty() {
                    col = col.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_3()
                            .rounded(px(12.))
                            .bg(rgb(WARN_CONTAINER()))
                            .child(div().text_sm().font_medium().text_color(rgb(WARN())).child("注意项"))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .children(p.warnings.iter().map(|w| {
                                        div().text_xs().text_color(rgb(WARN())).child(format!("• {w}"))
                                    })),
                            ),
                    );
                }
                col.into_any_element()
            },
            None,
            window,
            cx,
        );
        let _ = title;
    }
}
