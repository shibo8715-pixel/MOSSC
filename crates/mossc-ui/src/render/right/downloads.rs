//! 下载页签渲染。

use super::*;

impl MosscWindow {
    pub(crate) fn render_downloads_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.state.as_ref() else {
            return div().into_any_element();
        };
        let downloads = state.downloads.clone();
        // 高频下载进度只更新界面会话覆盖，未收到覆盖时回退到完整状态快照。
        let download_tasks = self
            .live_download_tasks
            .clone()
            .unwrap_or_else(|| state.download_tasks.clone());
        let has_download_tasks = !download_tasks.is_empty();
        let compact_downloads = state.compact_download_list;
        let show_download_details = state.show_download_details;
        let mut col = div()
            .id("downloads-tab")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(16.))
            .py(px(12.))
            .gap(px(8.))
            .child(section_header(
                IconName::Download,
                tr_static("下载"),
                None,
                None,
            ));

        // 手动粘贴 N 网 nxm:// 链接入口（不依赖浏览器协议唤起，也可处理其它浏览器的下载链接）。
        let nxm_input = self.inputs.nxm_link.clone();
        let nxm_input_btn = self.inputs.nxm_link.clone();
        col = col.child(
            div()
                .id("download-nxm-card")
                .test_support()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(m3::SHAPE_M))
                .bg(glass(PANEL(), 0xA6))
                .border_1()
                .border_color(glass(BORDER_SOFT(), 0xCC))
                .shadow_sm()
                .child(
                    div()
                        .text_size(px(m3::TYPE_BODY_M))
                        .font_medium()
                        .text_color(rgb(TEXT()))
                        .child(tr_static("手动粘贴 nxm:// 下载链接")),
                )
                .child(
                    div()
                        .id("download-nxm-tip")
                        .test_support()
                        .aria_label("自动下载失效时，请手动粘贴。")
                        .text_size(px(m3::TYPE_BODY_S))
                        .text_color(rgb(MUTED()))
                        .child(tr_static("自动下载失效时，请手动粘贴。")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .id("download-nxm-input")
                                .test_support()
                                .child(Input::new(&nxm_input).aria_label("N 网 nxm 下载链接")),
                        )
                        .child(
                            Button::new("download-nxm-submit")
                                .primary()
                                .compact()
                                .rounded(px(m3::SHAPE_FULL))
                                .label(tr_static("解析并下载"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let raw = nxm_input_btn.read(cx).value().trim().to_string();
                                    if raw.is_empty() {
                                        this.status_text = "请先粘贴 N 网 nxm:// 下载链接".into();
                                        this.status_is_error = true;
                                        cx.notify();
                                        return;
                                    }
                                    this.dispatch(AppCommand::HandleNxmLink(raw), window, cx);
                                    nxm_input_btn.update(cx, |s, cx| s.set_value("", window, cx));
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(m3::TYPE_BODY_S))
                        .text_color(rgb(MUTED()))
                        .whitespace_normal()
                        .child(tr_static("需先在设置 → Nexus Mods 配置 API Key；解析成功后会多线程、多链路下载到下载目录，并自动显示进度、速度与容量。")),
                ),
        );

        // 活动/失败下载任务：展示状态、进度条、速度、容量、线程/链路数与剩余时间。
        if !download_tasks.is_empty() {
            let active_count = download_tasks.iter().filter(|t| t.phase.is_active()).count();
            col = col.child(
                div()
                    .pt(px(2.))
                    .w_full()
                    .child(sub_heading(format!(
                        "下载任务（{active_count} 个进行中）"
                    ))),
            );
        }
        for t in download_tasks {
            let task_id = t.id;
            let phase = t.phase;
            let active = phase.is_active();
            let pct = t.percent().clamp(0.0, 100.0);
            let total_text = if t.total > 0 {
                format_download_bytes(t.total)
            } else {
                "未知大小".into()
            };
            let detail = format!(
                "{} / {} · {} · {} 线程 / {} 链路 · 剩余 {}",
                format_download_bytes(t.downloaded),
                total_text,
                format_download_speed(t.speed_bps),
                t.connections.max(1),
                t.link_count.max(1),
                format_download_eta(t.downloaded, t.total, t.speed_bps),
            );
            let header = if t.mod_name == t.file_name {
                format!("{}  ·  {:.0}%", t.mod_name, pct)
            } else {
                format!("{}  ·  {}  ·  {:.0}%", t.mod_name, t.file_name, pct)
            };
            let error_text = t.error.clone().unwrap_or_default();
            let status_color = match phase {
                DownloadPhase::Failed => DANGER(),
                DownloadPhase::Completed => GREEN_BAR(),
                DownloadPhase::Canceled => MUTED(),
                _ => ACCENT_COLOR(),
            };
            col = col.child(
                div()
                    .id(ElementId::Name(format!("download-task-{task_id}").into()))
                    .test_support()
                    .aria_label(format!(
                        "{header} · {} · {detail}{}",
                        phase.label(),
                        if error_text.is_empty() {
                            String::new()
                        } else {
                            format!(" · {error_text}")
                        }
                    ))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(m3::SHAPE_M))
                    .bg(glass(PANEL(), 0x96))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0x80))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                Icon::new(IconName::Download)
                                    .w(px(18.))
                                    .h(px(18.))
                                    .flex_shrink_0()
                                    .text_color(rgb(ACCENT_COLOR())),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .font_medium()
                                    .text_color(rgb(TEXT()))
                                    .child(header),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(m3::TYPE_BODY_S))
                                    .font_medium()
                                    .text_color(rgb(status_color))
                                    .child(phase.label()),
                            )
                            .when(active, |d| {
                                d.child(
                                    Button::new(ElementId::Name(
                                        format!("cancel-download-{task_id}").into(),
                                    ))
                                    .outline()
                                    .compact()
                                    .rounded(px(m3::SHAPE_FULL))
                                    .label("取消")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch(
                                            AppCommand::CancelDownload(task_id),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            })
                            .when(!active, |d| {
                                let retryable = matches!(
                                    phase,
                                    DownloadPhase::Failed | DownloadPhase::Canceled
                                );
                                d.when(retryable, |d| {
                                    d.child(
                                        Button::new(ElementId::Name(
                                            format!("retry-download-{task_id}").into(),
                                        ))
                                        .outline()
                                        .compact()
                                        .rounded(px(m3::SHAPE_FULL))
                                        .label("重试")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.dispatch(
                                                AppCommand::RetryDownload(task_id),
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                })
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("dismiss-download-{task_id}").into(),
                                    ))
                                    .outline()
                                    .compact()
                                    .rounded(px(m3::SHAPE_FULL))
                                    .label("关闭")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch(
                                            AppCommand::DismissDownloadTask(task_id),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w_full()
                            .rounded(px(3.))
                            .bg(rgb(THUMB_BG()))
                            .child(
                                div()
                                    .h(px(6.))
                                    .w(relative((pct / 100.0).clamp(0.0, 1.0)))
                                    .rounded(px(3.))
                                    .bg(rgb(status_color)),
                            ),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("download-task-detail-{task_id}").into()))
                            .test_support()
                            .aria_label(detail.clone())
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(detail),
                    )
                    .when(!error_text.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(DANGER()))
                                .child(format!("失败原因：{error_text}")),
                        )
                    }),
            );
        }

        col = col.child(
            div()
                .w_full()
                .child(sub_heading(format!("已下载文件（{}）", downloads.len()))),
        );
        if downloads.is_empty() && !has_download_tasks {
            col = col.child(
                div()
                    .py(px(12.))
                    .text_size(px(m3::TYPE_BODY_M))
                    .text_color(rgb(MUTED()))
                    .child("暂无下载项"),
            );
        }
        let busy = self.state.as_ref().is_some_and(|s| s.background_jobs > 0);
        let menu_entity = cx.entity();
        for (ix, r) in downloads.into_iter().enumerate() {
            let name = r.name.clone();
            let is_zip = !r.is_dir
                && (r.name.to_ascii_lowercase().ends_with(".zip")
                    || r.name.to_ascii_lowercase().ends_with(".7z")
                    || r.name.to_ascii_lowercase().ends_with(".rar"));
            let lower_name = r.name.to_ascii_lowercase();
            let installed_mod = state.download_installed.get(&lower_name).cloned();
            let is_installed = installed_mod.is_some();
            let has_source_hint = state
                .download_meta_for(&r.name)
                .and_then(|m| m.source_url())
                .is_some()
                || is_installed;
            let install_name = r.name.clone();
            let menu_name_install = r.name.clone();
            let menu_name_reinstall = r.name.clone();
            let menu_name_source = r.name.clone();
            let menu_name_info = r.name.clone();
            let v_install = menu_entity.clone();
            let v_reinstall = menu_entity.clone();
            let v_source = menu_entity.clone();
            let v_info = menu_entity.clone();
            let install_btn = if is_zip {
                div()
                    .child(
                        Button::new(ElementId::Name(format!("install-download-{ix}").into()))
                            .primary()
                            .compact()
                            .rounded(px(m3::SHAPE_FULL))
                            .label(if busy { "后台任务中…" } else { "安装" })
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.dispatch(
                                    AppCommand::PreviewInstall(install_name.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .into_any_element()
            } else {
                div().into_any_element()
            };
            col = col.child(
                div()
                    .id(ElementId::Name(format!("download-row-{ix}").into()))
                    .test_support()
                    .h(px(if compact_downloads { 34. } else { 44. }))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .rounded(px(m3::SHAPE_M))
                    .bg(glass(PANEL(), 0x96))
                    .border_1()
                    .border_color(glass(BORDER_SOFT(), 0x80))
                    .hover(|s| s.bg(glass(HOVER(), 0xA6)).border_color(glass(ACCENT_COLOR(), 0x55)))
                    .active(|s| s.bg(glass(SELECT_BG(), 0xA8)))
                    .context_menu(move |menu, _, _| {
                        let v_install = v_install.clone();
                        let n_install = menu_name_install.clone();
                        let v_reinstall = v_reinstall.clone();
                        let n_reinstall = menu_name_reinstall.clone();
                        let v_source = v_source.clone();
                        let n_source = menu_name_source.clone();
                        let v_info = v_info.clone();
                        let n_info = menu_name_info.clone();
                        menu.item(
                            PopupMenuItem::new("安装模组")
                                .disabled(!is_zip || busy)
                                .on_click(move |_, window, cx| {
                                    v_install.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::PreviewInstall(n_install.clone()),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("重新安装")
                                .disabled(!is_zip || busy || !is_installed)
                                .on_click(move |_, window, cx| {
                                    v_reinstall.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::PreviewReinstall(n_reinstall.clone()),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("来源网页")
                                .disabled(!has_source_hint)
                                .on_click(move |_, window, cx| {
                                    v_source.update(cx, |this, cx| {
                                        this.dispatch(
                                            AppCommand::OpenDownloadSource(n_source.clone()),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new("模组信息").on_click(move |_, window, cx| {
                                v_info.update(cx, |this, cx| {
                                    this.dispatch(
                                        AppCommand::LoadDownloadInfo(n_info.clone()),
                                        window,
                                        cx,
                                    )
                                });
                            }),
                        )
                    })
                    .child(Icon::new(IconName::FileText).w(px(18.)).h(px(18.)).flex_shrink_0().text_color(rgb(MUTED())))
                    .child(div().flex_1().min_w(px(0.)).truncate().font_medium().child(r.name.clone()))
                    .when(show_download_details, |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(m3::TYPE_BODY_S))
                                .text_color(rgb(MUTED()))
                                .child(r.detail.clone()),
                        )
                    })
                    .child(install_btn)
                    .child(
                        Button::new(ElementId::Name(format!("delete-download-{ix}").into()))
                            .outline()
                            .compact()
                            .rounded(px(m3::SHAPE_FULL))
                            .label("删除")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_confirm(
                                    PendingAction::DeleteDownload(name.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
        }
        col.into_any_element()
    }
}
