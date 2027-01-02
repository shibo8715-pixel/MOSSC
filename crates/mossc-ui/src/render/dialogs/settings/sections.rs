//! 设置面板各分类的表单渲染（通用/主题/列表/路径/Nexus/插件/策略/诊断/实例）。

use super::*;

impl SettingsPanel {
    pub(super) fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let language = Self::dropdown_row(
            "settings-language-select",
            tr_static("语言"),
            tr_static("默认跟随系统语言（简体中文/英语/俄语）；其他系统语言回退英语；安装外部语言包后可在下拉框选择。"),
            "settings-language-select-label",
            &self.language_select,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("语言"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(language)
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("下载列表"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(self.toggle_row(
                        "settings-toggle-download-details",
                        self.toggles.show_download_details,
                        tr_static("显示元信息"),
                        Some(tr_static("在下载列表显示文件大小、类型等附加信息。")),
                        SettingToggle::ShowDownloadDetails,
                        cx,
                    ))
                    .child(self.toggle_row(
                        "settings-toggle-compact-downloads",
                        self.toggles.compact_download_list,
                        tr_static("紧凑列表"),
                        Some(tr_static("缩小下载项行高，一屏显示更多条目。")),
                        SettingToggle::CompactDownloadList,
                        cx,
                    ))
                    .child(self.download_option_row(
                        "settings-download-speed",
                        tr_static("下载限速"),
                        tr_static("限制单个下载任务占用的总带宽；点击切换档位（不限速 / 256 KB/s / 1 MB/s / 4 MB/s）。"),
                        |d| {
                            let cur = d.download_speed_limit_kbps;
                            let next = match cur {
                                0 => 256,
                                n if n < 1024 => 1024,
                                n if n < 4096 => 4096,
                                4096 => 0,
                                _ => 0,
                            };
                            let label = if cur == 0 {
                                "不限速".into()
                            } else if cur >= 1024 {
                                format!("{} MB/s", cur / 1024)
                            } else {
                                format!("{cur} KB/s")
                            };
                            (
                                label,
                                AppCommand::SetDownloadOptions {
                                    speed_limit_kbps: next,
                                    retry_count: d.download_retry_count,
                                    max_concurrent: d.download_max_concurrent,
                                },
                            )
                        },
                        cx,
                    ))
                    .child(self.download_option_row(
                        "settings-download-retries",
                        tr_static("失败自动重试"),
                        tr_static("任务失败后按退避间隔自动重试的轮数，并自动切换可用 CDN 链路。"),
                        |d| {
                            let cur = d.download_retry_count;
                            let next = match cur {
                                1 => 2,
                                2 => 3,
                                3 => 5,
                                5 => 8,
                                _ => 3,
                            };
                            (
                                format!("{cur} 次"),
                                AppCommand::SetDownloadOptions {
                                    speed_limit_kbps: d.download_speed_limit_kbps,
                                    retry_count: next,
                                    max_concurrent: d.download_max_concurrent,
                                },
                            )
                        },
                        cx,
                    ))
                    .child(self.download_option_row(
                        "settings-download-concurrency",
                        tr_static("并发下载队列"),
                        tr_static("同时进行的下载任务上限；超出的链接自动排队并在空出槽位后依次开始。"),
                        |d| {
                            let cur = d.download_max_concurrent;
                            let next = match cur {
                                1 => 2,
                                2 => 3,
                                3 => 4,
                                _ => 1,
                            };
                            (
                                format!("{cur} 个"),
                                AppCommand::SetDownloadOptions {
                                    speed_limit_kbps: d.download_speed_limit_kbps,
                                    retry_count: d.download_retry_count,
                                    max_concurrent: next,
                                },
                            )
                        },
                        cx,
                    ))
                    .into_any_element(),
            ))
            .child(Self::field_note(tr_static(
                "提示：保存后会写入 settings.toml 并立即重新加载当前实例；取消不会修改任何配置。",
            )))
            .into_any_element()
    }

    pub(super) fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Self::dropdown_row(
            "settings-theme-select",
            tr_static("主题"),
            tr_static("内置白底蓝/紫/红/绿主题与深色主题，或已安装的外部主题文件；可使用左侧栏“安装主题”安装。"),
            "settings-theme-select-label",
            &self.theme_select,
        );
        let reset_item = crate::view::theme_select_items(&self.data.themes)
            .into_iter()
            .next()
            .unwrap_or_else(|| "Light".into());
        let theme_select = self.theme_select.clone();
        let reset_btn = Button::new("settings-reset-theme")
            .outline()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::RotateCcw)
            .label(tr_static("恢复默认蓝色主题"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let select = theme_select.clone();
                let item = reset_item.clone();
                select.update(cx, |s, cx| {
                    s.set_selected_value(&item, window, cx);
                });
                cx.notify();
            }));
        let colors = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(Self::color_row(tr_static("主强调色"), ACCENT_COLOR()))
            .child(Self::color_row(tr_static("选中背景"), SELECT_BG()))
            .child(Self::color_row(tr_static("覆盖提示"), GREEN_BAR()))
            .child(Self::color_row(tr_static("被覆盖提示"), ORANGE_BAR()))
            .child(Self::color_row(tr_static("警告"), WARN()))
            .child(Self::color_row(tr_static("危险操作"), DANGER()))
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("主题"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(reset_btn),
                    )
                    .into_any_element(),
            ))
            .child(Self::card(tr_static("颜色"), colors))
            .child(Self::field_note(tr_static(
                "白底为主题底色，主题色用于按钮、选中、边框与亚克力区域；外部主题可通过左侧栏“安装主题”安装。",
            )))
            .into_any_element()
    }

    pub(super) fn render_mod_list(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("模组列表"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(self.toggle_row(
                        "settings-toggle-collapse-on-start",
                        self.toggles.collapse_separators_on_start,
                        tr_static("启动时折叠全部分组符"),
                        Some(tr_static("启动后自动折叠分组符分组；展开/折叠仅会话状态，不写盘。")),
                        SettingToggle::CollapseSeparatorsOnStart,
                        cx,
                    ))
                    .child(self.toggle_row(
                        "settings-toggle-show-unmanaged",
                        self.toggles.show_unmanaged_mods,
                        tr_static("显示非托管条目"),
                        Some(tr_static("在模组列表显示游戏本体、DLC 与 Creation Club 条目。")),
                        SettingToggle::ShowUnmanagedMods,
                        cx,
                    ))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("可折叠分组符"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(Self::fixed_check_row(tr_static("分组符默认折叠状态仅保存在当前会话")))
                    .child(Self::fixed_check_row(tr_static("分组符与 Overwrite 居中磁贴式展示")))
                    .child(Self::fixed_check_row(tr_static("选中模组时仅在折叠状态高亮相关分组符")))
                    .into_any_element(),
            ))
            .into_any_element()
    }

    pub(super) fn render_paths(&self) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("目录配置"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(MosscWindow::labeled_input(tr_static("模组目录"), &self.mods))
                    .child(MosscWindow::labeled_input(
                        tr_static("Overwrite 目录"),
                        &self.overwrite,
                    ))
                    .child(MosscWindow::labeled_input(
                        tr_static("实例配置文件（MOSSC.ini）"),
                        &self.instance,
                    ))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("派生路径（只读）"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(Self::path_kv(tr_static("数据根"), &self.data.data_root))
                    .child(Self::path_kv(tr_static("下载目录"), &self.data.downloads_dir))
                    .child(Self::path_kv(tr_static("配置档案根"), &self.data.profiles_dir))
                    .child(Self::path_kv(tr_static("当前档案目录"), &self.data.profile_dir))
                    .child(Self::path_kv(tr_static("受管理游戏"), &self.data.game_dir))
                    .into_any_element(),
            ))
            .child(Self::field_note(tr_static(
                "路径为必填项，留空会被拒绝；保存时会确认目录/配置文件有效后重载实例。所有目录必须是可写入的。",
            )))
            .into_any_element()
    }

    pub(super) fn render_nexus(&self, cx: &mut Context<Self>) -> AnyElement {
        let configured = !self.data.nexus_username.trim().is_empty()
            || !self.data.nexus_api_key.trim().is_empty();
        let status_text = if configured {
            tr_static("已获取 N 网许可")
        } else {
            tr_static("尚未获取许可")
        };
        let user = self.nexus_user.clone();
        let key = self.nexus_key.clone();
        let view = self.view.clone();
        let clear_btn = Button::new("settings-clear-nexus")
            .outline()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::X)
            .label(tr_static("清除配置"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                user.update(cx, |s, cx| s.set_value("", window, cx));
                key.update(cx, |s, cx| s.set_value("", window, cx));
                cx.notify();
            }));
        let view_open = view.clone();
        let one_click_btn = Button::new("settings-nexus-oneclick")
            .primary()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::Globe)
            .label(tr_static("一键配置"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_open.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(AppCommand::OpenNexusAccountPage, window, cx);
                });
            }));
        let view_register = view.clone();
        let register_btn = Button::new("settings-register-nxm")
            .outline()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::Globe)
            .label(tr_static("注册 nxm 下载关联"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_register.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(AppCommand::RegisterNxmProtocol, window, cx);
                });
            }));
        let view_check = view.clone();
        let check_btn = Button::new("settings-check-nexus")
            .outline()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::RotateCcw)
            .label(tr_static("检测连接"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_check.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(AppCommand::CheckNexusConnection, window, cx);
                });
            }));
        let status_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .px(px(10.))
                    .py(px(3.))
                    .rounded(px(m3::SHAPE_FULL))
                    .bg(rgb(if configured { CYAN_BG() } else { SURFACE_LOW() }))
                    .text_size(px(m3::TYPE_LABEL_S))
                    .font_medium()
                    .text_color(rgb(if configured { ON_TINT() } else { MUTED() }))
                    .child(status_text),
            )
            .child(div().flex_1());
        let mut action_row = div().flex().items_center().gap(px(8.)).child(one_click_btn).child(register_btn);
        if configured {
            action_row = action_row.child(check_btn).child(clear_btn);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("Nexus Mods 账号"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(status_row)
                    .child(
                        div()
                            .id("settings-nexus-user")
                            .test_support()
                            .child(MosscWindow::labeled_input(
                                tr_static("N 网用户名（手动配置）"),
                                &self.nexus_user,
                            )),
                    )
                    .child(
                        div()
                            .id("settings-nexus-key")
                            .test_support()
                            .child(MosscWindow::labeled_input(
                                tr_static("个人 API Key（手动配置）"),
                                &self.nexus_key,
                            )),
                    )
                    .child(action_row)
                    .child(Self::field_note(tr_static(
                        "MOSSC 尚未上架 N 网：可点击“一键配置”在浏览器打开 N 网账户页获取 API Key，再回到这里手动填写用户名与 API Key；填写后点击底部“保存并重载”，保存后可点击“检测连接”测试连通性。保存后可在 N 网模组页点击“模组管理器下载（Mod Manager Download）”，MOSSC 会通过 nxm 关联自动打开并开始下载（如无反应可点击“注册 nxm 下载关联”）。",
                    )))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("Nexus 连接"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(Self::field_note(tr_static(
                        "API Key 管理页：https://www.nexusmods.com/users/myaccount?tab=api",
                    )))
                    .child(Self::field_note(tr_static(
                        "当前为本地配置模式：用户名与 API Key 仅保存在本机 settings.toml 中，不会自动联网或上传。",
                    )))
                    .into_any_element(),
            ))
            .into_any_element()
    }

    pub(super) fn render_plugins(&self, cx: &mut Context<Self>) -> AnyElement {
        let loot_dir = self.data.loot_dir.trim();
        let (master_status, user_status) = if loot_dir.is_empty() {
            (
                tr_static("未检测到 LOOT 数据目录").to_owned(),
                tr_static("未检测到 LOOT 数据目录").to_owned(),
            )
        } else {
            let dir = std::path::Path::new(loot_dir);
            let status = |name: &str| {
                let p = dir.join(name);
                if p.is_file() {
                    format!("{} · {}", tr_static("已找到"), p.display())
                } else {
                    format!("{} · {}", tr_static("未找到"), p.display())
                }
            };
            (status("masterlist.yaml"), status("userlist.yaml"))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("插件标志"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(self.toggle_row(
                        "settings-toggle-dirty-flags",
                        self.toggles.show_dirty_plugin_flags,
                        tr_static("显示 LOOT 脏插件标志"),
                        Some(tr_static("在插件“标志”列显示 ITM / UDR / NAV 琥珀色徽章。")),
                        SettingToggle::ShowDirtyPluginFlags,
                        cx,
                    ))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("插件诊断"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(Self::path_kv(tr_static("LOOT 数据目录"), loot_dir))
                    .child(Self::path_kv(tr_static("masterlist"), &master_status))
                    .child(Self::path_kv(tr_static("userlist"), &user_status))
                    .child(Self::field_note(tr_static(
                        "脏插件标志只读解析自本机 LOOT YAML，不会自动清理插件；排序与清理请通过左侧可执行程序启动 LOOT / SSEEdit。",
                    )))
                    .into_any_element(),
            ))
            .into_any_element()
    }

    pub(super) fn render_workarounds(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = self.view.clone();
        let reset_layout = Button::new("settings-reset-layout")
            .outline()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::RotateCcw)
            .label(tr_static("重置窗口结构"))
            .on_click(cx.listener(move |_this, _, _, cx| {
                let view = view.clone();
                view.update(cx, |win, cx| {
                    win.left_ratio = DEFAULT_LEFT_RATIO;
                    win.mod_cols = DEFAULT_MOD_COLS;
                    win.plugin_cols = DEFAULT_PLUGIN_COLS;
                    win.status_text = "已重置窗口布局（分栏比例与列宽恢复默认）".into();
                    win.status_is_error = false;
                    cx.notify();
                });
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("选项"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(Self::fixed_check_row(tr_static("程序运行时锁定界面并暂停渲染")))
                    .child(Self::fixed_check_row(tr_static("启动执行程序不再弹出确认框")))
                    .child(Self::fixed_check_row(tr_static("USVFS 映射未变化时复用缓存")))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("窗口结构"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(Self::field_note(tr_static(
                        "恢复默认左右分栏比例与模组/插件列宽；不会修改 modlist、插件顺序或任何游戏文件。",
                    )))
                    .child(div().flex().items_center().gap(px(8.)).child(reset_layout))
                    .into_any_element(),
            ))
            .child(Self::field_note(tr_static(
                "当前版本不提供自定义代理、Steam 登录或可执行程序黑名单；如遇启动异常请查看“诊断”页日志路径。",
            )))
            .into_any_element()
    }

    pub(super) fn render_diagnostics(&self, cx: &mut Context<Self>) -> AnyElement {
        let log_level = match std::env::var("MOSSC_USVFS_LOG_LEVEL")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("debug") => tr_static("Debug（环境变量覆盖）"),
            Some("warning") => tr_static("Warning（环境变量覆盖）"),
            Some("error") => tr_static("Error（环境变量覆盖）"),
            _ => tr_static("Info（推荐默认）"),
        };
        let loot_dir = self.data.loot_dir.trim();
        let view_export = self.view.clone();
        let export_btn = Button::new("settings-export-diagnostics")
            .primary()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::Download)
            .label(tr_static("导出诊断包"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_export.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(AppCommand::ExportDiagnostics, window, cx);
                });
            }));
        let view_open_dir = self.view.clone();
        let open_dir_btn = Button::new("settings-open-diagnostics-dir")
            .outline()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::FolderOpen)
            .label(tr_static("打开诊断目录"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_open_dir.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(
                        AppCommand::OpenExplorer(ExplorerTarget::DiagnosticsFolder),
                        window,
                        cx,
                    );
                });
            }));
        let last_export = self.view.read(cx).last_diag_export.clone();
        let mut package_card = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(MUTED()))
                    .child(tr_static(
                        "把日志、模组列表、插件顺序、实例信息与系统环境打成一个 ZIP 压缩包，出问题时可直接发给排查人员；压缩包不包含账号、API Key 或 Cookie。",
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(export_btn)
                    .child(open_dir_btn),
            );
        if let Some(path) = last_export {
            package_card = package_card.child(
                div()
                    .id("settings-last-diag-export")
                    .test_support()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(MUTED()))
                    .child(format!("{}：{}", tr_static("上次导出"), path)),
            );
        } else {
            package_card = package_card.child(Self::field_note(tr_static(
                "导出位置：数据根下的 diagnostics 文件夹（带 UTC 时间戳的 MOSSC-diagnostics-*.zip）。",
            )));
        }
        let view_modlist = self.view.clone();
        let modlist_btn = Button::new("settings-export-modlist")
            .outline()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::Download)
            .label(tr_static("导出模组清单"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_modlist.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(AppCommand::ExportModList, window, cx);
                });
            }));
        let last_modlist_export = self.view.read(cx).last_modlist_export.clone();
        let mut modlist_card = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(MUTED()))
                    .child(tr_static(
                        "导出当前配置档案的可分享纯文本清单：已启用模组的名称、优先级、版本与 N 网 ID，以及插件顺序；不包含本机路径、账号、API Key 或 Cookie。",
                    )),
            )
            .child(div().flex().items_center().gap(px(8.)).child(modlist_btn));
        if let Some(path) = last_modlist_export {
            modlist_card = modlist_card.child(
                div()
                    .id("settings-last-modlist-export")
                    .test_support()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(MUTED()))
                    .child(format!("{}：{}", tr_static("上次导出"), path)),
            );
        } else {
            modlist_card = modlist_card.child(Self::field_note(tr_static(
                "导出位置：数据根下的 diagnostics 文件夹（带 UTC 时间戳的 MOSSC-modlist-*.txt）。",
            )));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(
                tr_static("诊断包"),
                package_card.into_any_element(),
            ))
            .child(Self::card(
                tr_static("可分享模组清单"),
                modlist_card.into_any_element(),
            ))
            .child(Self::card(
                tr_static("日志和崩溃日志"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(Self::path_kv(tr_static("日志目录"), &self.data.logs_dir))
                    .child(Self::path_kv(tr_static("USVFS 日志"), &self.data.usvfs_log))
                    .child(Self::path_kv(tr_static("日志等级"), log_level))
                    .child(Self::field_note(tr_static(
                        "日志保存在软件安装根目录（管理器根目录）的 logs 文件夹中；排查问题时可压缩日志后提供。",
                    )))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("内置 LOOT"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(Self::path_kv(tr_static("LOOT 数据目录"), loot_dir))
                    .child(Self::field_note(tr_static(
                        "脏插件标志读取自 masterlist.yaml / userlist.yaml（只读，不运行 LOOT）。",
                    )))
                    .into_any_element(),
            ))
            .child(Self::card(
                tr_static("虚拟文件系统"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(MosscWindow::kv("VFS", "Parallel USVFS 1.1.0"))
                    .child(MosscWindow::kv(tr_static("虚拟 Data"), tr_static("按启用模组顺序缓存，Overwrite 变化时失效")))
                    .into_any_element(),
            ))
            .into_any_element()
    }

    pub(super) fn render_advanced(&self, cx: &mut Context<Self>) -> AnyElement {
        let info = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(MosscWindow::kv(tr_static("数据根"), self.data.data_root.as_str()))
            .child(MosscWindow::kv(
                tr_static("设置文件"),
                self.data.settings_file.as_str(),
            ))
            .child(MosscWindow::kv(
                tr_static("当前档案"),
                self.data.profile_name.as_str(),
            ))
            .child(MosscWindow::kv(
                tr_static("当前执行程序"),
                if self.data.selected_executable.is_empty() {
                    tr_static("（未选择）")
                } else {
                    self.data.selected_executable.as_str()
                },
            ));
        let status = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .text_size(px(m3::TYPE_BODY_S))
            .text_color(rgb(MUTED()))
            .child(div().child(tr_static("• 启动加速：虚拟文件映射未变化时复用缓存；USVFS 日志默认 Info 级。")))
            .child(div().child(tr_static("• 脏插件：读取本机 LOOT 的 masterlist.yaml / userlist.yaml。")))
            .child(div().child(tr_static("• 安装与修改：始终经过原子写与可回滚流程。")))
            .child(div().child(tr_static("• 可执行程序：请在左侧“配置可执行程序”中编辑。")))
            .into_any_element();
        let view_import = self.view.clone();
        let import_btn = Button::new("settings-import-mo2")
            .primary()
            .compact()
            .rounded(px(m3::SHAPE_FULL))
            .icon(IconName::FolderOpen)
            .label(tr_static("选择 MO2 数据根目录并导入…"))
            .on_click(cx.listener(move |_this, _, window, cx| {
                let view = view_import.clone();
                view.update(cx, |win, cx| {
                    win.dispatch(AppCommand::BrowseMo2ImportDirectory(None), window, cx);
                });
            }));
        let thorough = self.mo2_thorough;
        let view_thorough = self.view.clone();
        let thorough_row = div()
            .id("settings-mo2-thorough")
            .test_support()
            .role(Role::CheckBox)
            .aria_label("彻底导入（复制后删除原 MO2 数据和 C 盘游戏数据）")
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .py(px(7.))
            .rounded(px(m3::SHAPE_S))
            .cursor_pointer()
            .hover(|s| s.bg(glass(HOVER(), 0xA6)))
            .child(
                div()
                    .size(px(20.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if thorough {
                        rgb(ACCENT_COLOR())
                    } else {
                        rgb(OUTLINE())
                    })
                    .bg(if thorough {
                        rgb(ACCENT_COLOR())
                    } else {
                        glass(PANEL(), 0xCC)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if thorough {
                        Icon::new(IconName::Check)
                            .w(px(14.))
                            .h(px(14.))
                            .text_color(rgb(ON_PRIMARY()))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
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
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(TEXT()))
                            .child(tr_static("彻底导入（复制后删除原 MO2 数据和 C 盘游戏数据）")),
                    )
                    .child(
                        div()
                            .text_size(px(m3::TYPE_BODY_S))
                            .text_color(rgb(MUTED()))
                            .child(tr_static(
                                "复制完成后，删除原 MO2 数据和 C 盘游戏数据；删除后无法恢复，点击导入后会再次确认。",
                            )),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let next = !this.mo2_thorough;
                this.mo2_thorough = next;
                let v = view_thorough.clone();
                v.update(cx, |win, cx| {
                    win.mo2_thorough_import = next;
                    cx.notify();
                });
                cx.notify();
            }));
        let mo2_import = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(m3::TYPE_BODY_S))
                    .text_color(rgb(MUTED()))
                    .child(tr_static(
                        "选择 MO2 数据根目录（包含 mods、overwrite、downloads、profiles 和 webcache 文件夹），MOSSC 会将其复制到本管理器的数据根目录 Mossc Mod（包含 mods、overwrite、downloads、instance、profiles、cache 和 tool 文件夹），并将 C 盘的游戏实例配置复制到 instance 文件夹。普通导入不会改动原 MO2 数据文件和 C 盘游戏文件；勾选“彻底导入”后，会删除原 MO2 数据和 C 盘游戏数据，由 MOSSC 彻底接管全部数据。",
                    )),
            )
            .child(thorough_row)
            .child(div().flex().items_center().gap(px(8.)).child(import_btn))
            .child(Self::field_note(tr_static(
                "导入后可在顶栏实例下拉中切换使用。",
            )))
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(Self::card(tr_static("实例概况"), info.into_any_element()))
            .child(Self::card(tr_static("功能状态"), status))
            .child(Self::card(tr_static("从 MO2 迁移导入"), mo2_import))
            .into_any_element()
    }
}
