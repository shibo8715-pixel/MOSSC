//! 只读与管理面板弹窗：模组信息、配置档案/实例管理、实例概况与安全模式。

use super::super::*;

impl MosscWindow {
    /// 只读信息面板（仅一个“关闭”按钮；无取消/确认写操作）。
    pub(crate) fn set_info_dialog(
        &mut self,
        dialog: ActiveDialog,
        title: &'static str,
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
            ok_text: tr_static("关闭"),
            danger: false,
            show_cancel: false,
            show_footer: true,
            padded: true,
            width,
            actions: Vec::new(),
            content: Rc::new(content),
        });
        let _ = window;
        cx.notify();
    }

    pub(crate) fn open_mod_info_dialog(
        &mut self,
        data: ModInfoData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_open = matches!(self.dialog, Some(ActiveDialog::ModInfo));
        if !already_open {
            self.mod_info_tab = 3;
        }
        let tab = self.mod_info_tab.min(8);
        self.mod_info_data = Some(data.clone());
        let view = cx.entity();
        let panel = cx.new(|_| ModInfoPanel {
            data,
            tab,
            view,
        });
        self.set_info_dialog(
            ActiveDialog::ModInfo,
            tr_static("模组信息"),
            move |_w, _cx| div().w_full().child(panel.clone()).into_any_element(),
            Some(760.),
            window,
            cx,
        );
    }

    /// 数据页文件“实时预览”弹窗（只读）：文本、可解码图片与二进制十六进制摘要。
    pub(crate) fn open_data_preview_dialog(
        &mut self,
        data: DataPreviewData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_info_dialog(
            ActiveDialog::DataPreview,
            tr_static("实时预览"),
            move |_w, _cx| {
                let d = &data;
                let mut col = div().flex().flex_col().gap_2().w_full();
                col = col
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(rgb(TEXT()))
                            .whitespace_normal()
                            .child(d.path.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(format!(
                                "来源：{} · 大小：{} · 修改时间：{}",
                                d.source,
                                mossc_app::format_size(d.size),
                                d.modified.clone().unwrap_or_else(|| "未知".into())
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(format!("磁盘位置：{}", d.full_path)),
                    );
                if let Some(note) = &d.note {
                    col = col.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(note.clone()),
                    );
                }
                match d.kind {
                    DataPreviewKind::Image => {
                        col = col.child(
                            div()
                                .id("data-preview-image")
                                .test_support()
                                .role(Role::Image)
                                .aria_label(d.path.clone())
                                .w_full()
                                .h(px(430.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(PANEL(), 0x99))
                                .border_1()
                                .border_color(glass(BORDER_SOFT(), 0x99))
                                .overflow_hidden()
                                .child(
                                    img(std::path::PathBuf::from(&d.full_path))
                                        .max_w_full()
                                        .max_h_full()
                                        .object_fit(ObjectFit::Contain),
                                ),
                        );
                    }
                    DataPreviewKind::Text => {
                        let content = d.text.as_deref().unwrap_or("");
                        let lines: Vec<AnyElement> = if content.is_empty() {
                            vec![div()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(MUTED()))
                                .child(tr_static("（空文件）"))
                                .into_any_element()]
                        } else {
                            content
                                .lines()
                                .map(|line| {
                                    div()
                                        .min_h(px(17.))
                                        .text_size(px(m3::TYPE_LABEL_M))
                                        .font_family(m3::MONO_FONT_FAMILY)
                                        .text_color(rgb(TEXT()))
                                        .child(line.to_owned())
                                        .into_any_element()
                                })
                                .collect()
                        };
                        col = col.child(
                            div()
                                .id("data-preview-text")
                                .test_support()
                                .w_full()
                                .max_h(px(430.))
                                .overflow_y_scrollbar()
                                .p(px(10.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(SURFACE_LOW(), 0xD8))
                                .border_1()
                                .border_color(glass(BORDER_SOFT(), 0xCC))
                                .flex()
                                .flex_col()
                                .children(lines),
                        );
                        if d.truncated {
                            col = col.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(WARN()))
                                    .child(tr_static("内容较长，仅显示前 64 KiB。")),
                            );
                        }
                    }
                    DataPreviewKind::Binary => {
                        let content = d.hex.as_deref().unwrap_or("");
                        let lines: Vec<AnyElement> = content
                            .lines()
                            .map(|line| {
                                div()
                                    .min_h(px(17.))
                                    .text_size(px(m3::TYPE_LABEL_M))
                                    .font_family(m3::MONO_FONT_FAMILY)
                                    .text_color(rgb(TEXT()))
                                    .child(line.to_owned())
                                    .into_any_element()
                            })
                            .collect();
                        col = col.child(
                            div()
                                .id("data-preview-hex")
                                .test_support()
                                .w_full()
                                .max_h(px(430.))
                                .overflow_y_scrollbar()
                                .p(px(10.))
                                .rounded(px(m3::SHAPE_M))
                                .bg(glass(SURFACE_LOW(), 0xD8))
                                .border_1()
                                .border_color(glass(BORDER_SOFT(), 0xCC))
                                .flex()
                                .flex_col()
                                .children(lines),
                        );
                    }
                }
                col.into_any_element()
            },
            Some(780.),
            window,
            cx,
        );
    }

    /// 打开/焕新配置档案管理器（数据来自只读 ProfileManager 事件）。
    pub(crate) fn open_profile_manager_dialog(
        &mut self,
        data: ProfileManagerData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let carry = if matches!(self.dialog, Some(ActiveDialog::ProfileManager)) {
            self.profile_panel
                .as_ref()
                .map(|p| p.read(cx).selected.clone())
        } else {
            None
        };
        let selected = carry
            .filter(|n| data.profiles.iter().any(|p| &p.name == n))
            .unwrap_or_else(|| {
                data.profiles
                    .iter()
                    .find(|p| p.is_current)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| data.current.clone())
            });
        self.profile_manager = Some(data.clone());
        let view = cx.entity();
        let input = self.inputs.manager_name.clone();
        let panel = cx.new(|_| ProfileManagerPanel {
            view,
            data,
            selected,
            prompt: None,
            input,
        });
        self.profile_panel = Some(panel.clone());
        self.set_info_dialog(
            ActiveDialog::ProfileManager,
            tr_static("配置档案"),
            move |_w, _cx| div().w_full().child(panel.clone()).into_any_element(),
            Some(760.),
            window,
            cx,
        );
    }

    /// 打开/焕新实例管理器（数据来自只读 InstanceManager 事件）。
    pub(crate) fn open_instance_manager_dialog(
        &mut self,
        data: InstanceManagerData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (carry, carry_prompt) = if matches!(
            self.dialog,
            Some(ActiveDialog::InstanceManager) | Some(ActiveDialog::ExplorerPicker)
        ) {
            self.instance_panel
                .as_ref()
                .map(|p| {
                    let p = p.read(cx);
                    (Some(p.selected.clone()), p.prompt)
                })
                .unwrap_or((None, None))
        } else {
            (None, None)
        };
        let selected = carry
            .filter(|ini| data.instances.iter().any(|i| &i.ini_path == ini))
            .unwrap_or_else(|| {
                data.instances
                    .iter()
                    .find(|i| i.is_current)
                    .map(|i| i.ini_path.clone())
                    .or_else(|| data.instances.first().map(|i| i.ini_path.clone()))
                    .unwrap_or_default()
            });
        self.instance_manager = Some(data.clone());
        let view = cx.entity();
        let input = self.inputs.manager_name.clone();
        let data_dir_input = self.inputs.manager_data_dir.clone();
        let game_path_input = self.inputs.manager_game_path.clone();
        let panel = cx.new(|_| InstanceManagerPanel {
            view,
            data,
            selected,
            prompt: carry_prompt,
            input,
            data_dir_input,
            game_path_input,
            confirm_delete: false,
        });
        self.instance_panel = Some(panel.clone());
        self.set_info_dialog(
            ActiveDialog::InstanceManager,
            tr_static("管理实例"),
            move |_w, _cx| div().w_full().child(panel.clone()).into_any_element(),
            Some(900.),
            window,
            cx,
        );
    }

    /// 左侧栏“管理实例”：先请求只读实例快照，收到 `AppEvent::InstanceManager` 后打开完整实例管理器。
    pub(crate) fn open_instance_info_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dropdown = None;
        self.hover_summary = SummaryHover::None;
        self.pending_instance_dropdown = false;
        self.pending_instance_dialog = true;
        self.dispatch(AppCommand::LoadInstanceManager, window, cx);
    }

    pub(crate) fn enter_safe_mode_ui(
        &mut self,
        reason: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 退回主界面：关闭下拉菜单、悬浮说明与其它弹窗，只保留安全模式警告弹窗。
        self.open_dropdown = None;
        self.hover_summary = SummaryHover::None;
        self.dialog_drag = None;
        self.dialog_offset = (0., 0.);
        self.dialog = None;
        self.dialog_view = None;
        self.open_safe_mode_dialog(reason, window, cx);
        cx.notify();
    }

    /// 安全模式警告弹窗：重大故障时关闭其它弹窗/浮层、返回主界面并显示原因与恢复说明。
    pub(crate) fn open_safe_mode_dialog(
        &mut self,
        reason: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reason_text = if reason.trim().is_empty() {
            tr("软件运行时发生未预期的重大故障").to_owned()
        } else {
            reason
        };
        self.set_info_dialog(
            ActiveDialog::SafeMode,
            tr_static("安全模式"),
            move |_w, _cx| {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .size(px(40.))
                                    .rounded_full()
                                    .bg(rgb(DANGER_CONTAINER()))
                                    .border_1()
                                    .border_color(glass(DANGER(), 0x66))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::CircleAlert)
                                            .w(px(22.))
                                            .h(px(22.))
                                            .text_color(rgb(DANGER())),
                                    ),
                            )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .font_semibold()
                                        .text_color(rgb(TEXT()))
                                        .child(tr("软件运行时检测到重大故障")),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(rgb(MUTED()))
                                        .whitespace_normal()
                                        .child(tr("已强制暂停所有受管进程并停止后台轮询，界面已返回主界面。")),
                                ),
                        ),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(glass(DANGER(), 0x55))
                            .bg(glass(DANGER_CONTAINER(), 0xCC))
                            .px(px(12.))
                            .py(px(9.))
                            .text_size(px(12.))
                            .line_height(px(19.))
                            .text_color(rgb(TEXT()))
                            .whitespace_normal()
                            .child(reason_text.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_size(px(12.))
                            .line_height(px(19.))
                            .text_color(rgb(MUTED()))
                            .whitespace_normal()
                            .child(tr("请先检查环境或日志（管理器根目录 logs 目录）。确认安全后点击下方按钮退出安全模式并恢复被暂停的进程；若问题持续出现，建议重启 MOSSC。")),
                    )
                    .into_any_element()
            },
            Some(620.),
            window,
            cx,
        );
        if let Some(view) = self.dialog_view.as_mut() {
            view.ok_text = tr_static("退出安全模式并恢复进程");
            view.danger = true;
        }
        cx.notify();
    }
}
