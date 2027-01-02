//! 左侧导航栏：配置档案下拉、可执行程序下拉 + 启动按钮、工具入口与左下角信息面板。

use super::*;

impl MosscWindow {
    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (
            selected_title,
            selected_icon,
            selected_idx,
            has_exe,
            running,
            launch_preparing,
            warn_count,
            conflict_unique_files,
            conflict_files,
            phase,
            nexus_username,
            nexus_key_configured,
            nexus_link_status,
            agent_name,
            agent_link_status,
            agent_port,
            scan_elapsed_ms,
            tool_plugins,
        ) = match self.state.as_ref() {
            Some(s) => (
                s.selected_executable_info()
                    .map(|e| e.title.clone())
                    .unwrap_or_else(|| tr_static("（未选择）").to_owned()),
                s.selected_executable_info().and_then(|e| e.icon_path.clone()),
                s.selected_executable,
                !s.executables.is_empty(),
                s.phase.is_running(),
                s.launch_preparing,
                s.visible_warning_count(),
                s.conflict_unique_files,
                s.conflict_files,
                s.phase,
                s.nexus_username.clone(),
                s.nexus_api_key_configured,
                s.nexus_link_status.clone(),
                s.agent_name.clone(),
                s.agent_link_status.clone(),
                s.agent_port,
                s.scan_elapsed_ms,
                s.tool_plugins.as_ref().clone(),
            ),
            None => (
                tr_static("（未选择）").to_owned(),
                None,
                None,
                false,
                false,
                false,
                0,
                0,
                0,
                Phase::Editing,
                String::new(),
                false,
                NexusLinkStatus::Unknown,
                DEFAULT_AGENT_NAME.to_owned(),
                AgentLinkStatus::Disabled,
                None,
                None,
                Vec::new(),
            ),
        };

        let brand = div()
            .h(px(60.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
            .child(
                div()
                    .id("brand-icon")
                    .test_support()
                    .size(px(36.))
                    .rounded(px(m3::SHAPE_M))
                    .overflow_hidden()
                    .border_1()
                    .border_color(glass_line(0xB8))
                    .shadow_sm()
                    .child(
                        // 与 exe 图标同源：蓝底金边简约几何小麦（构建时内嵌，不依赖外部文件）。
                        img(std::sync::Arc::new(Image::from_bytes(
                            ImageFormat::Png,
                            include_bytes!("../../assets/wheat-ui.png").to_vec(),
                        )))
                        .w(px(36.))
                        .h(px(36.))
                        .object_fit(ObjectFit::Cover),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(m3::TYPE_TITLE_M))
                            .font_semibold()
                            .line_height(px(20.))
                            .text_color(rgb(TEXT()))
                            .child("MOSSC"),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_LABEL_S))
                            .line_height(px(14.))
                            .text_color(rgb(MUTED()))
                            .child(tr_static("Skyrim SE 模组管理")),
                    ),
            );

        let exe_trigger = self.sidebar_select(
            "exe-dropdown",
            &format!("配置可执行程序：{selected_title}"),
            Some(selected_title),
            Some(IconName::SquarePlay),
            selected_icon,
            34.,
            cx,
            |this, cx| {
                this.open_dropdown = if this.open_dropdown == Some(DropdownKind::Executable) {
                    None
                } else {
                    Some(DropdownKind::Executable)
                };
                this.hover_summary = SummaryHover::None;
                cx.notify();
            },
        );
        let exe_row = div()
            .px(px(10.))
            .h(px(38.))
            .flex()
            .items_center()
            .child(div().w_full().min_w_0().child(exe_trigger));
        // 主操作两行布局：第一行整宽启动框（与下方选择框同款胶囊形状，主题色底 + 包边金纹），
        // 第二行整宽可执行程序选择框。
        let launch_ready = has_exe && !running && !launch_preparing;
        let launch_label = if running {
            tr_static("运行中")
        } else if launch_preparing {
            tr_static("正在准备…")
        } else {
            tr_static("启动")
        };
        let launch_button = div()
            .id("btn-run")
            .test_support()
            .occlude()
            .role(Role::Button)
            .aria_label(tr_static("启动所选可执行程序").to_owned())
            .w_full()
            .h(px(44.))
            .relative()
            .overflow_hidden()
            .rounded(px(m3::SHAPE_FULL))
            .bg(rgb(ACCENT_COLOR()))
            .border_1()
            .border_color(rgb(if launch_ready { 0xD9B65C } else { 0x8C7A55 }))
            .shadow_sm()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .when(launch_ready, |d| {
                d.cursor_pointer()
                    .hover(|s| {
                        s.bg(rgb(ACCENT_HOVER()))
                            .border_color(rgb(0xF2D488))
                    })
                    .active(|s| s.bg(rgb(ACCENT_ACTIVE())).opacity(0.94))
            })
            .when(!launch_ready, |d| d.opacity(0.55))
            .child(
                // 中心对称的金色包边花纹（透明底 PNG，仅沿圆角边缘与左右两端向内延伸，中央文字区留空）。
                img(std::sync::Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    include_bytes!("../../assets/btn-gold-rosette.png").to_vec(),
                )))
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(ObjectFit::Fill),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(7.))
                    .child(
                        Icon::new(IconName::Play)
                            .w(px(16.))
                            .h(px(16.))
                            .text_color(rgb(0xFFE8A8)),
                    )
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_semibold()
                            .line_height(px(18.))
                            .text_color(rgb(0xFFF4D2))
                            .child(launch_label),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if !launch_ready {
                    return;
                }
                this.open_dropdown = None;
                this.hover_summary = SummaryHover::None;
                this.dispatch(AppCommand::Run, window, cx);
            }));
        let launch_row = div()
            .px(px(10.))
            .h(px(44.))
            .flex()
            .items_center()
            .child(launch_button);

        let install_item = self.sidebar_item(
            "tb-install",
            tr_static("安装模组"),
            IconName::Inbox,
            false,
            false,
            None,
            running,
            cx,
            |this, window, cx| {
                this.open_dropdown = None;
                this.hover_summary = SummaryHover::None;
                this.dispatch(AppCommand::BrowseInstallFolder(None), window, cx);
            },
        );
        let manage_files_item = self.sidebar_item(
            "sb-manage-files",
            tr_static("管理文件"),
            IconName::FolderOpen,
            false,
            false,
            None,
            false,
            cx,
            |this, _, cx| {
                this.open_dropdown = if this.open_dropdown == Some(DropdownKind::ManageFiles) {
                    None
                } else {
                    Some(DropdownKind::ManageFiles)
                };
                this.hover_summary = SummaryHover::None;
                this.status_text = "管理文件：选择要打开的文件夹".into();
                this.status_is_error = false;
                cx.notify();
            },
        );
        let manage_profiles_item = self.sidebar_item(
            "sb-manage-profiles",
            tr_static("管理档案"),
            IconName::FolderOpen,
            false,
            false,
            None,
            false,
            cx,
            |this, window, cx| {
                this.open_dropdown = None;
                this.hover_summary = SummaryHover::None;
                this.dispatch(AppCommand::LoadProfileManager, window, cx);
            },
        );
        let manage_item = self.sidebar_item(
            "sb-manage",
            tr_static("管理实例"),
            IconName::FolderTree,
            false,
            false,
            None,
            false,
            cx,
            |this, window, cx| {
                this.open_dropdown = None;
                this.open_instance_info_dialog(window, cx);
            },
        );
        let agent_item = self.sidebar_item(
            "sb-agent",
            tr_static("人工智能"),
            IconName::Bot,
            false,
            false,
            None,
            false,
            cx,
            |this, window, cx| {
                this.open_dropdown = None;
                this.hover_summary = SummaryHover::None;
                this.dispatch(AppCommand::LoadAgentChoices, window, cx);
            },
        );
        let refresh_item = self.sidebar_item(
            "sb-refresh",
            tr_static("刷新列表"),
            IconName::RefreshCw,
            false,
            false,
            None,
            running,
            cx,
            |this, window, cx| {
                this.hover_summary = SummaryHover::None;
                this.dispatch(AppCommand::Refresh, window, cx);
            },
        );
        let edit_exe_item = self.sidebar_item(
            "btn-edit-exe",
            tr_static("程序配置"),
            IconName::Pencil,
            false,
            false,
            None,
            !has_exe || running,
            cx,
            move |this, window, cx| {
                let idx = this
                    .state
                    .as_ref()
                    .and_then(|s| s.selected_executable)
                    .or(selected_idx)
                    .unwrap_or(0);
                this.hover_summary = SummaryHover::None;
                this.dispatch(AppCommand::LoadExecutableEditor(idx), window, cx);
            },
        );
        let bell_item = self.sidebar_item(
            "tb-bell",
            tr_static("警告通知"),
            IconName::Bell,
            false,
            false,
            if warn_count > 0 { Some(warn_count) } else { None },
            false,
            cx,
            |this, _, cx| this.open_warnings(cx),
        );

        // 左下角运行信息：冲突警告、启动/刷新耗时、文件扫描速率、N 网账号与链接状态、运行阶段，
        // 不重复模组列表/插件列表工具条里的激活数与分类统计。
        // 每个模块：左侧圆角图标徽章 + 右侧完整文案（不截断，可换行），模块间用细分割线隔开。
        let info_item = |id: &'static str,
                         icon: IconName,
                         label: &'static str,
                         value: String,
                         value_color: u32,
                         tint_bg: u32,
                         detail: String,
                         extra_lines: Vec<(String, u32)>|
         -> AnyElement {
            let aria = if extra_lines.is_empty() {
                format!("{label}：{value} · {detail}")
            } else {
                let joined = extra_lines
                    .iter()
                    .map(|(line, _)| line.as_str())
                    .collect::<Vec<_>>()
                    .join(" · ");
                format!("{label}：{value} · {joined} · {detail}")
            };
            div()
                .id(id)
                .test_support()
                .role(Role::Status)
                .aria_label(aria)
                .flex_none()
                .w_full()
                .flex()
                .items_center()
                .gap(px(7.))
                .py(px(1.))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(24.))
                        .rounded(px(m3::SHAPE_S))
                        .bg(glass(tint_bg, 0xE6))
                        .border_1()
                        .border_color(glass(value_color, 0x42))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(icon)
                                .w(px(14.))
                                .h(px(14.))
                                .text_color(rgb(value_color)),
                        ),
                )
                .child({
                    let mut text_col = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(0.))
                        .child(
                            div()
                                .w_full()
                                .text_size(px(m3::TYPE_LABEL_S))
                                .font_medium()
                                .line_height(px(14.))
                                .text_color(rgb(MUTED()))
                                .child(label),
                        );
                    // 主值可留空（例如 N 网账号信息统一改为下方等权明细行）。
                    if !value.is_empty() {
                        text_col = text_col.child(
                            div()
                                .w_full()
                                .text_size(px(13.))
                                .font_semibold()
                                .line_height(px(16.))
                                .text_color(rgb(value_color))
                                .truncate()
                                .child(value),
                        );
                    }
                    text_col.children(extra_lines.into_iter().map(|(extra, color)| {
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .size(px(4.))
                                        .rounded_full()
                                        .bg(rgb(color)),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(px(11.))
                                        .font_medium()
                                        .line_height(px(15.))
                                        .text_color(rgb(color))
                                        .truncate()
                                        .child(extra),
                                )
                        }))
                })
                .into_any_element()
        };
        let info_divider = || -> AnyElement {
            div()
                .flex_shrink_0()
                .h(px(1.))
                .mx(px(4.))
                .bg(glass(BORDER_SOFT(), 0xB8))
                .into_any_element()
        };

        let scanned_files = conflict_unique_files + conflict_files;
        let (warning_value, warning_color, warning_tint, warning_detail) = if warn_count == 0 {
            (
                tr_static("无").to_owned(),
                GREEN_BAR(),
                GREEN_BG(),
                tr_static("未检测到加载或冲突警告").to_owned(),
            )
        } else {
            (
                format!("{warn_count} {}", tr_static("条")),
                DANGER(),
                DANGER_CONTAINER(),
                format!(
                    "{} {} {}",
                    tr_static("点击左侧通知可查看"),
                    warn_count,
                    tr_static("条警告详情")
                ),
            )
        };
        let refresh_detail = match self.last_refresh_ms {
            Some(ms) => format!(
                "{} {}",
                tr_static("最近手动刷新"),
                format_elapsed_ms(ms)
            ),
            None => tr_static("启动冷加载实测 · 尚未刷新").to_owned(),
        };
        let scan_detail = if scanned_files > 0 {
            format!(
                "{} {} {}",
                tr_static("共读取"),
                format_count(scanned_files),
                tr_static("个文件")
            )
        } else {
            tr_static("尚无扫描数据").to_owned()
        };
        let (phase_value, phase_color, phase_tint, phase_detail) = if running {
            (
                tr(phase_label(phase)),
                WARN(),
                WARN_CONTAINER(),
                tr_static("已锁定编辑并暂停界面渲染").to_owned(),
            )
        } else {
            (
                tr(phase_label(phase)),
                GREEN_BAR(),
                GREEN_BG(),
                tr_static("编辑态 · 界面可自由操作").to_owned(),
            )
        };

        let warnings_block = info_item(
            "info-warnings",
            IconName::CircleAlert,
            tr_static("冲突警告"),
            warning_value,
            warning_color,
            warning_tint,
            warning_detail,
            Vec::new(),
        );
        let startup_block = info_item(
            "info-startup",
            IconName::Activity,
            tr_static("启动速度"),
            format_elapsed_ms(self.startup_ms),
            ACCENT_COLOR(),
            CYAN_BG(),
            refresh_detail,
            Vec::new(),
        );
        // 文件扫描耗时：与“启动速度”相同，显示实际耗时而非速率。
        let scan_value = scan_elapsed_ms
            .map(format_elapsed_ms)
            .unwrap_or_else(|| tr_static("—").to_owned());
        let scan_block = info_item(
            "info-scan-rate",
            IconName::RefreshCw,
            tr_static("扫描耗时"),
            scan_value,
            ACCENT_COLOR(),
            CYAN_BG(),
            scan_detail,
            Vec::new(),
        );
        // 账号、状态统一为等权明细行（账号不再用大号强调色显示）。
        let nexus_account_text = if nexus_username.trim().is_empty() {
            format!("{}：—", tr_static("账号"))
        } else {
            format!("{}：{}", tr_static("账号"), nexus_username)
        };
        let nexus_detail = if !nexus_username.trim().is_empty() {
            if nexus_key_configured {
                tr_static("API Key 已配置").to_owned()
            } else {
                tr_static("尚未配置 API Key").to_owned()
            }
        } else if nexus_key_configured {
            tr_static("尚未填写用户名").to_owned()
        } else {
            tr_static("请在设置中配置账号").to_owned()
        };
        // N 网状态文案统一为“状态：链接成功/链接失败/…”，与 Agent 栏保持一致。
        let (nexus_link_text, nexus_link_color) = match &nexus_link_status {
            NexusLinkStatus::Unknown => {
                if nexus_key_configured {
                    (
                        format!("{}：{}", tr_static("状态"), tr_static("未检测")),
                        MUTED(),
                    )
                } else {
                    (
                        format!(
                            "{}：{}",
                            tr_static("状态"),
                            tr_static("未配置 API Key")
                        ),
                        MUTED(),
                    )
                }
            }
            NexusLinkStatus::Checking => (
                format!("{}：{}", tr_static("状态"), tr_static("正在检测…")),
                WARN(),
            ),
            NexusLinkStatus::Ok => (
                format!("{}：{}", tr_static("状态"), tr_static("链接成功")),
                GREEN_BAR(),
            ),
            NexusLinkStatus::Failed(_) => (
                format!("{}：{}", tr_static("状态"), tr_static("链接失败")),
                DANGER(),
            ),
        };
        let nexus_block = info_item(
            "info-nexus",
            IconName::Globe,
            tr_static("N 网账号"),
            String::new(),
            if nexus_username.trim().is_empty() && !nexus_key_configured {
                MUTED()
            } else {
                ACCENT_COLOR()
            },
            CYAN_BG(),
            nexus_detail,
            vec![
                (nexus_account_text, TEXT()),
                (nexus_link_text, nexus_link_color),
            ],
        );
        // Agent 面板：与 N 网信息统一为等权明细行（Agent 名称 + 状态），不再单独放大强调名称。
        let (agent_link_text, agent_link_color) = match &agent_link_status {
            AgentLinkStatus::Disabled => (
                format!("{}：{}", tr_static("状态"), tr_static("未启用")),
                MUTED(),
            ),
            AgentLinkStatus::Waiting => (
                format!("{}：{}", tr_static("状态"), tr_static("等待连接")),
                ACCENT_COLOR(),
            ),
            AgentLinkStatus::Connected(_) => (
                format!("{}：{}", tr_static("状态"), tr_static("已连接")),
                GREEN_BAR(),
            ),
        };
        let agent_detail = match agent_port {
            Some(port) => format!("{} 127.0.0.1:{port}", tr_static("本地通道")),
            None => tr_static("本地通道未启动").to_owned(),
        };
        let agent_name_text = format!("{}：{}", tr_static("Agent"), agent_name);
        let agent_block = info_item(
            "info-agent",
            IconName::Bot,
            tr_static("外部 Agent"),
            String::new(),
            if matches!(agent_link_status, AgentLinkStatus::Disabled) {
                MUTED()
            } else {
                ACCENT_COLOR()
            },
            CYAN_BG(),
            agent_detail,
            vec![
                (agent_name_text, TEXT()),
                (agent_link_text, agent_link_color),
            ],
        );
        let phase_block = info_item(
            "info-phase",
            IconName::Layers,
            tr_static("运行阶段"),
            phase_value,
            phase_color,
            phase_tint,
            phase_detail,
            Vec::new(),
        );

        // 运行信息面板：按内容自适应高度，不再预留固定空白；释放的高度由上方导航区均匀分配。
        let summary_card = div()
            .flex_none()
            .px(px(10.))
            .pt(px(4.))
            .pb(px(6.))
            .flex()
            .flex_col()
            .child(
                div()
                    .w_full()
                    .rounded(px(m3::SHAPE_L))
                    .bg(glass(PANEL(), 0xC4))
                    .border_1()
                    .border_color(glass_line(0xD0))
                    .shadow_sm()
                    .px(px(10.))
                    .py(px(6.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .pb(px(2.))
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(rgb(ACCENT_COLOR())),
                            )
                            .child(
                                div()
                                    .text_size(px(m3::TYPE_LABEL_S))
                                    .font_semibold()
                                    .text_color(rgb(MUTED()))
                                    .line_height(px(14.))
                                    .child(tr_static("运行信息")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .pt(px(2.))
                            .child(warnings_block)
                            .child(info_divider())
                            .child(startup_block)
                            .child(info_divider())
                            .child(scan_block)
                            .child(info_divider())
                            .child(nexus_block)
                            .child(info_divider())
                            .child(agent_block)
                            .child(info_divider())
                            .child(phase_block),
                    ),
            );

        let plugin_items: Vec<AnyElement> = vec![
            self.sidebar_item(
                "tb-plugin-install",
                tr_static("安装插件"),
                IconName::Puzzle,
                false,
                false,
                None,
                running,
                cx,
                |this, window, cx| {
                    this.open_dropdown = None;
                    this.hover_summary = SummaryHover::None;
                    this.dispatch(
                        AppCommand::BrowseExtension {
                            kind: ExtensionKind::Plugin,
                            path: None,
                        },
                        window,
                        cx,
                    );
                },
            ),
            self.sidebar_item(
                "tb-theme-install",
                tr_static("安装主题"),
                IconName::Palette,
                false,
                false,
                None,
                running,
                cx,
                |this, window, cx| {
                    this.open_dropdown = None;
                    this.hover_summary = SummaryHover::None;
                    this.dispatch(
                        AppCommand::BrowseExtension {
                            kind: ExtensionKind::Theme,
                            path: None,
                        },
                        window,
                        cx,
                    );
                },
            ),
            self.sidebar_item(
                "tb-language-install",
                tr_static("安装语言"),
                IconName::Languages,
                false,
                false,
                None,
                running,
                cx,
                |this, window, cx| {
                    this.open_dropdown = None;
                    this.hover_summary = SummaryHover::None;
                    this.dispatch(
                        AppCommand::BrowseExtension {
                            kind: ExtensionKind::Language,
                            path: None,
                        },
                        window,
                        cx,
                    );
                },
            ),
            self.sidebar_item(
                "tb-plugin-run",
                tr_static("执行插件"),
                IconName::Play,
                false,
                false,
                None,
                running || tool_plugins.is_empty(),
                cx,
                |this, _window, cx| {
                    this.hover_summary = SummaryHover::None;
                    this.open_dropdown = if matches!(
                        this.open_dropdown,
                        Some(DropdownKind::RunPlugin)
                    ) {
                        None
                    } else {
                        Some(DropdownKind::RunPlugin)
                    };
                    cx.notify();
                },
            ),
        ];

        // 导航区整体弹性布局：所有分组标题与按钮作为同级子项，剩余高度在它们之间均匀分配，
        // 从而让主操作、工作区、工具、工具插件内的按钮间距保持一致。
        let nav = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .justify_between()
            .child(Self::sidebar_caption(tr_static("主操作")))
            .child(launch_row)
            .child(exe_row)
            .child(Self::sidebar_caption(tr_static("工作区")))
            .child(install_item)
            .child(manage_files_item)
            .child(manage_profiles_item)
            .child(manage_item)
            .child(agent_item)
            .child(Self::sidebar_caption(tr_static("工具")))
            .child(refresh_item)
            .child(edit_exe_item)
            .child(bell_item)
            .child(Self::sidebar_caption(tr_static("工具插件")))
            .children(plugin_items);

        div()
            .id("mossc-sidebar")
            .test_support()
            .w(px(sidebar_width(self.last_window_width)))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(linear_gradient(
                180.,
                linear_color_stop(glass(SURFACE(), 0xD8), 0.),
                linear_color_stop(glass(PANE(), 0xA6), 1.),
            ))
            .border_r_1()
            .border_color(glass_line(0x99))
            .child(brand)
            .child(nav)
            .child(summary_card)
            .into_any_element()
    }

    pub(crate) fn sidebar_caption(label: &'static str) -> AnyElement {
        div()
            .px(px(20.))
            .pt(px(5.))
            .pb(px(1.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(6.))
                    .h(px(2.))
                    .rounded_full()
                    .bg(glass(ACCENT_COLOR(), 0xC0)),
            )
            .child(
                div()
                    .text_size(px(m3::TYPE_LABEL_S))
                    .font_medium()
                    .text_color(rgb(MUTED()))
                    .line_height(px(14.))
                    .child(label),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sidebar_item(
        &self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
        selected: bool,
        primary: bool,
        badge: Option<usize>,
        disabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let listener = cx.listener(move |this, _, window, cx| action(this, window, cx));
        let (fg, icon_fg) = if primary {
            (ON_PRIMARY(), ON_PRIMARY())
        } else if selected {
            (ON_SELECT(), ACCENT_COLOR())
        } else {
            (TEXT(), MUTED())
        };
        let base = div()
            .id(id)
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(label.to_owned())
            .mx(px(10.))
            .h(px(38.))
            .px(px(12.))
            .rounded(px(m3::SHAPE_FULL))
            .flex()
            .items_center()
            .gap(px(9.))
            .when(primary, |d| d.bg(rgb(ACCENT_COLOR())).shadow_sm())
            .when(selected && !primary, |d| {
                d.bg(glass(SELECT_BG(), 0xCC))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x38))
                    .shadow_sm()
            })
            .when(!primary && !selected, |d| {
                d.hover(|s| s.bg(glass(HOVER(), 0xB8)))
                    .active(|s| s.bg(glass(SELECT_BG(), 0xA8)))
            })
            .when(primary, |d| d.active(|s| s.opacity(0.88)))
            .when(disabled, |d| d.opacity(0.42))
            .when(!disabled && !primary, |d| d.cursor_pointer())
            .when(!disabled, |d| d.on_click(listener))
            .child(
                Icon::new(icon)
                    .w(px(17.))
                    .h(px(17.))
                    .flex_shrink_0()
                    .text_color(rgb(icon_fg)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .font_medium()
                    .line_height(px(18.))
                    .text_color(rgb(fg))
                    .truncate()
                    .child(label),
            );
        let base = if let Some(count) = badge {
            let badge_body = div()
                .min_w(px(20.))
                .h(px(20.))
                .px(px(5.))
                .rounded_full()
                .bg(rgb(DANGER()))
                .text_color(rgb(ON_PRIMARY()))
                .text_size(px(m3::TYPE_LABEL_S))
                .font_medium()
                .flex()
                .items_center()
                .justify_center()
                .child(count.to_string());
            if id == "tb-bell" {
                base.child(
                    div()
                        .id("tb-bell-badge")
                        .test_support()
                        .aria_label(count.to_string())
                        .child(badge_body),
                )
            } else {
                base.child(badge_body)
            }
        } else {
            base
        };
        base.child(self.anchor_capture(id)).into_any_element()
    }

    /// 侧边栏下拉选择器（配置档案 / 可执行程序）：图标 + 当前值 + 箭头整体居中。
    pub(crate) fn sidebar_select(
        &self,
        id: &'static str,
        aria: &str,
        label: Option<String>,
        icon: Option<IconName>,
        image: Option<String>,
        height: f32,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let listener = cx.listener(move |this, _, _, cx| action(this, cx));
        // 与 Overwrite 胶囊同语言的“宝石徽章 + 珠光渐变 + 主题描边”选择器：
        // 不透明实体渐变保证不会与下方列表文字叠影，同时比纯白胶囊更有层次。
        let badge = if let Some(image) = image {
            div()
                .flex_shrink_0()
                .size(px(24.))
                .rounded_full()
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(glass(CYAN_BG(), 0xF2), 0.),
                    linear_color_stop(glass(PANEL(), 0xFF), 1.),
                ))
                .border_1()
                .border_color(glass(ACCENT_COLOR(), 0x55))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    img(std::path::PathBuf::from(image))
                        .w(px(17.))
                        .h(px(17.))
                        .object_fit(ObjectFit::Contain),
                )
        } else if let Some(icon) = icon {
            div()
                .flex_shrink_0()
                .size(px(24.))
                .rounded_full()
                .bg(linear_gradient(
                    135.,
                    linear_color_stop(glass(ACCENT_COLOR(), 0x3A), 0.),
                    linear_color_stop(glass(CYAN_BG(), 0xF2), 1.),
                ))
                .border_1()
                .border_color(glass(ACCENT_COLOR(), 0x55))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(icon)
                        .w(px(13.))
                        .h(px(13.))
                        .text_color(rgb(ACCENT_COLOR())),
                )
        } else {
            div().flex_shrink_0().size(px(24.))
        };
        let mut trigger = div()
            .id(id)
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(aria.to_owned())
            .w_full()
            .h(px(height))
            .px(px(5.))
            .pr(px(7.))
            .rounded(px(m3::SHAPE_FULL))
            .bg(linear_gradient(
                90.,
                linear_color_stop(glass(CYAN_BG(), 0xE6), 0.),
                linear_color_stop(glass(PANEL(), 0xFF), 1.),
            ))
            .border_1()
            .border_color(glass(ACCENT_COLOR(), 0x52))
            .shadow_sm()
            .flex()
            .items_center()
            .gap(px(7.))
            .cursor_pointer()
            .hover(|s| {
                s.bg(linear_gradient(
                    90.,
                    linear_color_stop(glass(SELECT_BG(), 0xE0), 0.),
                    linear_color_stop(glass(PANEL(), 0xFF), 0.66),
                ))
                .border_color(glass(ACCENT_COLOR(), 0xA6))
                .shadow_md()
            })
            .active(|s| s.opacity(0.9))
            .on_click(listener)
            .child(badge);
        if let Some(label) = label {
            trigger = trigger.child(
                div()
                    .id(ElementId::Name(format!("{id}-label").into()))
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(m3::TYPE_LABEL_M))
                    .font_semibold()
                    .line_height(px(16.))
                    .text_color(rgb(TEXT()))
                    .text_align(TextAlign::Center)
                    .truncate()
                    .child(label),
            );
        }
        trigger = trigger
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(22.))
                    .rounded_full()
                    .bg(glass(CYAN_BG(), 0xCC))
                    .border_1()
                    .border_color(glass(ACCENT_COLOR(), 0x30))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .w(px(13.))
                            .h(px(13.))
                            .text_color(rgb(ACCENT_COLOR())),
                    ),
            )
            .child(self.anchor_capture(id));
        trigger.into_any_element()
    }

}
