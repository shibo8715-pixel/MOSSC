//! 事件应用、后台轮询任务、视图重建、选择切换、命令派发与模组/插件启停入口。

use super::*;

impl MosscWindow {
    /// Running 阶段释放非必要 UI 视图缓存（退出时由 StateUpdated 重建）。
    pub(crate) fn release_ui_caches(&mut self) {
        self.mod_view.clear();
        self.plugin_view.clear();
        self.mod_row_sizes = Rc::new(Vec::new());
        self.plugin_row_sizes = Rc::new(Vec::new());
        self.mod_summary = ModSummary::default();
        self.plugin_summary = PluginSummary::default();
        self.hover_summary = SummaryHover::None;
        self.ui_caches_released = true;
    }

    // ───────────────────────── 视图缓存 ─────────────────────────

    pub(crate) fn rebuild_views(&mut self) {
        self.rebuild_mod_view();
        self.rebuild_plugin_view();
    }

    pub(crate) fn rebuild_mod_view(&mut self) {
        let Some(state) = self.state.as_ref() else {
            self.mod_view.clear();
            self.mod_row_sizes = Rc::new(Vec::new());
            self.mod_summary = ModSummary::default();
            return;
        };
        let mut next = build_mod_view_filtered(state, &self.mod_filter, self.mod_group.as_deref());
        if !state.show_unmanaged_mods {
            next.retain(|v| {
                state
                    .mods
                    .get(v.row_idx)
                    .is_some_and(|m| m.kind != ModKind::Unmanaged)
            });
        }
        // 筛选结果未变化（例如后台扫描只补充了冲突统计）时保留原视图与行尺寸 Rc，
        // 避免虚拟列表重建导致滚动跳动或闪烁；渲染仍从最新 state 读取动态数据。
        if next != self.mod_view {
            self.mod_view = next;
        }
        if self.mod_row_sizes.len() != self.mod_view.len() {
            self.mod_row_sizes = Rc::new(vec![size(px(100.), px(ROW_H)); self.mod_view.len()]);
        }
        let mut s = ModSummary {
            backups: state.mod_order_backup_count,
            ..Default::default()
        };
        for m in &state.mods {
            match m.kind {
                ModKind::Enabled => {
                    s.enabled += 1;
                    s.mods += 1;
                }
                ModKind::Disabled => s.mods += 1,
                ModKind::SeparatorExpanded | ModKind::SeparatorCollapsed => s.separators += 1,
                ModKind::Unmanaged => s.unmanaged += 1,
                ModKind::Overwrite => {}
            }
        }
        self.mod_summary = s;
    }

    pub(crate) fn rebuild_plugin_view(&mut self) {
        let Some(state) = self.state.as_ref() else {
            self.plugin_view.clear();
            self.plugin_row_sizes = Rc::new(Vec::new());
            self.plugin_summary = PluginSummary::default();
            return;
        };
        let next = build_plugin_view(state, &self.plugin_filter, self.plugin_group);
        if next != self.plugin_view {
            self.plugin_view = next;
        }
        if self.plugin_row_sizes.len() != self.plugin_view.len() {
            self.plugin_row_sizes = Rc::new(vec![size(px(100.), px(ROW_H)); self.plugin_view.len()]);
        }
        let mut s = PluginSummary::default();
        for p in &state.plugins {
            let ext = p.ext.to_ascii_lowercase();
            let active = p.active;
            s.total += 1;
            if active {
                s.active += 1;
            }
            let is_esm = ext == "esm";
            let is_esp = ext == "esp";
            let is_esl = ext == "esl";
            if is_esm && p.is_light {
                s.esh += 1;
                if active {
                    s.esh_active += 1;
                }
            } else if is_esm {
                s.esm += 1;
                if active {
                    s.esm_active += 1;
                }
            } else if is_esp && p.is_light {
                // ESPFE 计入轻量插件（ESL）。
                s.esl += 1;
                if active {
                    s.esl_active += 1;
                }
            } else if is_esp {
                s.esp += 1;
                if active {
                    s.esp_active += 1;
                }
            } else if is_esl {
                s.esl += 1;
                if active {
                    s.esl_active += 1;
                }
            }
        }
        self.plugin_summary = s;
    }

    pub(super) fn on_state_updated(&mut self, state: std::sync::Arc<AppState>) {
        let mods_changed = self.state.as_ref().is_none_or(|old| {
            old.mods != state.mods || old.show_unmanaged_mods != state.show_unmanaged_mods
        });
        let plugins_changed = self
            .state
            .as_ref()
            .is_none_or(|old| old.plugins != state.plugins);
        let caches_released = std::mem::take(&mut self.ui_caches_released);
        let mods = &state.mods;
        if let Some(sel) = &self.selected_mod {
            if !mods.iter().any(|m| m.name.eq_ignore_ascii_case(sel)) {
                self.selected_mod = None;
            }
        }
        self.selected_mods.retain(|sel| {
            mods.iter()
                .any(|m| m.name.eq_ignore_ascii_case(sel) && !m.kind.is_separator())
        });
        if self.selected_mods.is_empty() {
            if let Some(sel) = &self.selected_mod {
                if mods
                    .iter()
                    .any(|m| m.name == *sel && !m.kind.is_separator() && m.kind != ModKind::Overwrite)
                {
                    self.selected_mods.push(sel.clone());
                }
            }
        }
        if let Some(sel) = &self.selected_plugin {
            if !state.plugins.iter().any(|p| p.name.eq_ignore_ascii_case(sel)) {
                self.selected_plugin = None;
            }
        }
        if let Some(sel) = &self.selected_save {
            if !state.saves.iter().any(|s| s.name == *sel) {
                self.selected_save = None;
                self.save_info = None;
                self.save_info_loading = false;
            }
        }
        self.selected_plugins.retain(|sel| {
            state.plugins.iter().any(|p| {
                p.name.eq_ignore_ascii_case(sel) && plugin_is_selectable(p)
            })
        });
        if self.selected_plugins.is_empty() {
            if let Some(sel) = &self.selected_plugin {
                if state
                    .plugins
                    .iter()
                    .any(|p| p.name == *sel && plugin_is_selectable(p))
                {
                    self.selected_plugins.push(sel.clone());
                }
            }
        }
        // 只有下载任务集合/数量真实变化时才释放高频进度覆盖；
        // 手动检查更新等无关状态刷新不打断下载列表显示。
        let downloads_changed = self.state.as_ref().is_none_or(|old| {
            old.download_tasks != state.download_tasks
                || old.downloads_active != state.downloads_active
        });
        if downloads_changed {
            self.live_download_tasks = None;
            self.live_downloads_active = None;
        }
        self.state = Some(state);
        if mods_changed || caches_released {
            self.rebuild_mod_view();
        }
        if plugins_changed || caches_released {
            self.rebuild_plugin_view();
        }
    }

    // ───────────────────────── 选择与左右联动 ─────────────────────────

    /// 切换左侧模组前缀分组筛选（`None` 表示无分组/显示全部）。
    pub(crate) fn select_mod_group(&mut self, group: Option<String>, cx: &mut Context<Self>) {
        self.mod_group = group;
        self.open_dropdown = None;
        self.rebuild_mod_view();
        cx.notify();
    }

    pub(crate) fn select_mod(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else { return };
        let Some(row) = state.mods.iter().find(|m| m.name == name) else {
            return;
        };
        if row.kind.is_separator() {
            return;
        }
        let wins = row.conflict_wins;
        let loses = row.conflict_loses;
        let overwrite_dir = (row.kind == ModKind::Overwrite).then(|| {
            state
                .overwrite_dir
                .to_string_lossy()
                .replace('\\', "/")
        });
        self.selected_mod = Some(name.to_owned());
        self.selected_mods.clear();
        if row.kind.is_ordinary() && row.id >= 0 {
            self.selected_mods.push(name.to_owned());
        }
        self.selected_plugin = None;
        self.selected_plugins.clear();
        self.open_dropdown = None;

        // 右侧滚动到该模组提供的第一个（当前可见）插件。
        if self.active_tab == MainTab::Plugins {
            if let Some(view_ix) = self.plugin_view.iter().position(|&pi| {
                state
                    .plugins
                    .get(pi)
                    .and_then(|p| p.source_mod.as_deref())
                    .is_some_and(|s| s.eq_ignore_ascii_case(name))
            }) {
                self.plugin_scroll.scroll_to_item(view_ix, ScrollStrategy::Center);
            }
        }
        self.status_text = if let Some(path) = overwrite_dir {
            if wins + loses > 0 {
                format!("已选择模组「{name}」｜ 输出目录：{path} ｜ 覆盖 {wins} ｜ 被覆盖 {loses}")
            } else {
                format!("已选择模组「{name}」｜ 输出目录：{path}")
            }
        } else if wins + loses > 0 {
            format!("已选择模组「{name}」｜ 覆盖 {wins} ｜ 被覆盖 {loses}")
        } else {
            format!("已选择模组「{name}」")
        };
        self.status_is_error = false;
        cx.notify();
    }

    /// Ctrl/Shift 多选点击：
    /// - 普通点击：单选；
    /// - Ctrl：切换该项是否在批量选择中；
    /// - Shift：从当前主选中项到点击项的范围选择（只纳入可批量操作的普通模组）。
    pub(crate) fn select_mod_with_modifiers(
        &mut self,
        name: &str,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.state.as_ref() else { return };
        let Some(row) = state.mods.iter().find(|m| m.name == name) else {
            return;
        };
        if row.kind.is_separator() {
            return;
        }
        if !ctrl && !shift {
            self.select_mod(name, cx);
            return;
        }
        if shift {
            let anchor = self.selected_mod.clone().unwrap_or_else(|| name.to_owned());
            let order: Vec<(String, bool)> = self
                .mod_view
                .iter()
                .filter_map(|v| state.mods.get(v.row_idx))
                .map(|m| (m.name.clone(), m.kind.is_ordinary() && m.id >= 0))
                .collect();
            let a = order
                .iter()
                .position(|(n, _)| n.eq_ignore_ascii_case(&anchor))
                .unwrap_or_else(|| order.iter().position(|(n, _)| n == name).unwrap_or(0));
            let b = order
                .iter()
                .position(|(n, _)| n == name)
                .unwrap_or(a);
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            self.selected_mods = order[lo..=hi]
                .iter()
                .filter(|(_, selectable)| *selectable)
                .map(|(n, _)| n.clone())
                .collect();
            self.selected_mod = Some(name.to_owned());
            if row.kind.is_ordinary() && row.id >= 0 && !self.selected_mods.iter().any(|n| n == name) {
                self.selected_mods.push(name.to_owned());
            }
            self.status_text = format!("已选择 {} 个模组", self.selected_mods.len());
            self.status_is_error = false;
            self.open_dropdown = None;
            cx.notify();
            return;
        }
        // Ctrl 切换
        if row.kind.is_ordinary() && row.id >= 0 {
            if let Some(pos) = self.selected_mods.iter().position(|n| n == name) {
                self.selected_mods.remove(pos);
            } else {
                self.selected_mods.push(name.to_owned());
            }
        } else {
            self.selected_mods.clear();
            self.selected_mods.push(name.to_owned());
        }
        self.selected_mod = Some(name.to_owned());
        self.selected_plugin = None;
        self.status_text = format!("已选择 {} 个模组", self.selected_mods.len());
        self.status_is_error = false;
        cx.notify();
    }

    /// 当前多选中的可批量操作普通模组 id 列表。
    pub(crate) fn selected_batch_mod_ids(&self) -> Vec<i64> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        state
            .mods
            .iter()
            .filter(|m| {
                m.kind.is_ordinary()
                    && m.id >= 0
                    && self.selected_mods.iter().any(|n| n == &m.name)
            })
            .map(|m| m.id)
            .collect()
    }

    
    /// 右键批量菜单：启用或停用当前多选模组。
    pub(crate) fn toggle_mods_batch(
        &mut self,
        ids: Vec<i64>,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hover_summary = SummaryHover::None;
        self.dispatch(AppCommand::SetModsEnabled { ids, enabled }, window, cx);
    }

    pub(crate) fn select_plugin(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(state) = self.state.as_ref() else { return };
        let Some(plugin) = state.plugins.iter().find(|p| p.name == name) else {
            return;
        };
        self.selected_plugin = Some(plugin.name.clone());
        self.selected_plugins.clear();
        if plugin_is_selectable(plugin) {
            self.selected_plugins.push(plugin.name.clone());
        }
        self.open_dropdown = None;
        let source = plugin.source_mod.clone();
        match source.as_deref() {
            Some("游戏本体") | None | Some("缺失") => {
                self.selected_mod = None;
                self.status_text = format!(
                    "插件「{}」来源：{}",
                    plugin.name,
                    source.as_deref().unwrap_or("缺失")
                );
            }
            Some("Overwrite") => {
                if state.mods.iter().any(|m| m.name == "Overwrite") {
                    self.selected_mod = Some("Overwrite".into());
                    if let Some(vix) = self
                        .mod_view
                        .iter()
                        .position(|v| state.mods.get(v.row_idx).is_some_and(|m| m.name == "Overwrite"))
                    {
                        self.mod_scroll.scroll_to_item(vix, ScrollStrategy::Center);
                    }
                } else {
                    self.selected_mod = None;
                }
                self.status_text = format!("插件「{}」来自模组「Overwrite」", plugin.name);
            }
            Some(src) => {
                self.selected_mod = Some(src.to_owned());
                if let Some(vix) = self.mod_view.iter().position(|v| {
                    state
                        .mods
                        .get(v.row_idx)
                        .is_some_and(|m| m.name.eq_ignore_ascii_case(src))
                }) {
                    self.mod_scroll.scroll_to_item(vix, ScrollStrategy::Center);
                }
                self.status_text = format!("插件「{}」来自模组「{src}」", plugin.name);
            }
        }
        self.status_is_error = false;
        cx.notify();
    }

    /// 右上角插件列表的 Ctrl/Shift 多选点击：
    /// - 普通点击：单选并联动左侧模组；
    /// - Ctrl：切换该项是否在批量选择中（仅非强制、非缺失插件）；
    /// - Shift：从当前主选中项到点击项的范围选择（只纳入可批量操作的插件）。
    pub(crate) fn select_plugin_with_modifiers(
        &mut self,
        name: &str,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.state.as_ref() else { return };
        let Some(plugin) = state.plugins.iter().find(|p| p.name == name) else {
            return;
        };
        if !ctrl && !shift {
            self.select_plugin(name, cx);
            return;
        }
        let selectable = plugin_is_selectable(plugin);
        if shift {
            let anchor = self
                .selected_plugin
                .clone()
                .unwrap_or_else(|| name.to_owned());
            let order: Vec<(String, bool)> = self
                .plugin_view
                .iter()
                .filter_map(|&pi| state.plugins.get(pi))
                .map(|p| (p.name.clone(), plugin_is_selectable(p)))
                .collect();
            let a = order
                .iter()
                .position(|(n, _)| n.eq_ignore_ascii_case(&anchor))
                .unwrap_or_else(|| order.iter().position(|(n, _)| n == name).unwrap_or(0));
            let b = order
                .iter()
                .position(|(n, _)| n == name)
                .unwrap_or(a);
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            self.selected_plugins = order[lo..=hi]
                .iter()
                .filter(|(_, ok)| *ok)
                .map(|(n, _)| n.clone())
                .collect();
            self.selected_plugin = Some(name.to_owned());
            if selectable && !self.selected_plugins.iter().any(|n| n == name) {
                self.selected_plugins.push(name.to_owned());
            }
            self.status_text = format!("已选择 {} 个插件", self.selected_plugins.len());
            self.status_is_error = false;
            self.open_dropdown = None;
            cx.notify();
            return;
        }
        if selectable {
            if let Some(pos) = self.selected_plugins.iter().position(|n| n == name) {
                self.selected_plugins.remove(pos);
            } else {
                self.selected_plugins.push(name.to_owned());
            }
        } else {
            self.selected_plugins.clear();
        }
        self.selected_plugin = Some(name.to_owned());
        self.status_text = format!("已选择 {} 个插件", self.selected_plugins.len());
        self.status_is_error = false;
        cx.notify();
    }

    /// 当前多选中的可批量操作插件名称（按插件列表顺序）。
    pub(crate) fn selected_batch_plugin_names(&self) -> Vec<String> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        state
            .plugins
            .iter()
            .filter(|p| {
                plugin_is_selectable(p)
                    && self.selected_plugins.iter().any(|n| n == &p.name)
            })
            .map(|p| p.name.clone())
            .collect()
    }

    /// 右键批量菜单：启用或停用当前多选插件。
    pub(crate) fn toggle_plugins_batch(
        &mut self,
        names: Vec<String>,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hover_summary = SummaryHover::None;
        self.dispatch(AppCommand::SetPluginsEnabled { names, enabled }, window, cx);
    }

    pub(crate) fn select_tab(&mut self, tab: MainTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.tab_switch_seq = self.tab_switch_seq.wrapping_add(1);
        }
        self.active_tab = tab;
        self.open_dropdown = None;
        if tab == MainTab::LaunchDiag {
            self.dispatch(AppCommand::RequestLaunchDiagnostics, window, cx);
        } else {
            cx.notify();
        }
    }

    /// 在模组信息弹窗中切换到上一个/下一个普通模组（跳过分组符）。
    pub(crate) fn open_adjacent_mod_info(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cur_id) = self.mod_info_data.as_ref().map(|d| d.id) else {
            return;
        };
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let ids: Vec<i64> = state
            .mods
            .iter()
            .filter(|r| !r.kind.is_separator())
            .map(|r| r.id)
            .collect();
        let Some(pos) = ids.iter().position(|id| *id == cur_id) else {
            return;
        };
        let len = ids.len();
        if len <= 1 {
            return;
        }
        let next_pos = if delta < 0 {
            (pos + len - 1) % len
        } else {
            (pos + 1) % len
        };
        let next_id = ids[next_pos];
        self.dispatch(AppCommand::LoadModInfo(next_id), window, cx);
    }

    // ───────────────────────── 命令派发与事件处理 ─────────────────────────

    pub(crate) fn dispatch(&mut self, cmd: AppCommand, window: &mut Window, cx: &mut Context<Self>) {
        let Some(svc) = self.service.as_mut() else {
            self.status_text = "应用服务未打开，无法执行操作".into();
            self.status_is_error = true;
            cx.notify();
            return;
        };
        let is_refresh = matches!(&cmd, AppCommand::Refresh);
        let connect_agent = matches!(&cmd, AppCommand::ConnectAgent { .. });
        let started = Instant::now();
        // 重大故障兜底：命令处理中若发生未捕获 panic，不让界面直接崩溃，而是强制进入安全模式。
        let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            svc.handle_command(cmd)
        }));
        let events = match handled {
            Ok(events) => events,
            Err(_) => svc.handle_command(AppCommand::EnterSafeMode {
                reason: "软件内部命令发生未捕获异常（panic），已自动进入安全模式".to_owned(),
            }),
        };
        if is_refresh {
            self.last_refresh_ms = Some(started.elapsed().as_secs_f64() * 1000.);
        }
        self.apply_events(events, window, cx);
        // 通用 Agent 接入：所有桌面 Agent 都通过系统剪贴板交接提示词，不绑定任何厂商深链。
        if connect_agent && !self.status_is_error {
            self.copy_agent_prompt_to_clipboard(cx);
        }
        if self.state.as_ref().is_some_and(|s| {
            !s.safe_mode && (s.background_jobs > 0 || s.downloads_active > 0)
                || !matches!(s.agent_link_status, mossc_app::AgentLinkStatus::Disabled)
        }) || self.mod_update_running
        {
            self.start_poll_task(window, cx);
        }
    }

    /// 把当前接入提示词写入系统剪贴板，供任意外部 Agent（桌面/网页/工作模式）直接粘贴。
    pub(crate) fn copy_agent_prompt_to_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self
            .service
            .as_ref()
            .and_then(|svc| svc.agent_prompt_text())
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    pub(crate) fn apply_events(
        &mut self,
        events: Vec<AppEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for event in events {
            match event {
                AppEvent::StateUpdated(state) => {
                    // 仅当主题或语言真实变化时才刷新全局 Theme / i18n，避免每次启用模组或后台任务完成都触发全量重绘。
                    let theme_sig = theme_fingerprint(&state.theme, &state.themes);
                    if self.applied_theme_sig != theme_sig {
                        let dark = crate::theme::apply_theme_selection(&state.theme, &state.themes);
                        crate::theme::sync_gpui_theme(cx, dark);
                        self.applied_theme_sig = theme_sig;
                    }
                    let lang_sig = language_fingerprint(&state.language, &state.languages);
                    if self.applied_language_sig != lang_sig {
                        crate::i18n::set_language_with_packages(&state.language, &state.languages);
                        self.applied_language_sig = lang_sig;
                    }
                    self.on_state_updated(state);
                }
                AppEvent::Status(msg) => {
                    self.status_text = msg;
                    self.status_is_error = false;
                }
                AppEvent::Error(msg) => {
                    self.status_text = msg.clone();
                    self.status_is_error = true;
                    // 安装/删除/启动进度弹窗进行中遇到失败：关闭进度弹窗并清理对应任务状态。
                    if matches!(self.dialog, Some(ActiveDialog::InstallProgress)) {
                        self.dialog = None;
                        self.dialog_view = None;
                        self.dialog_drag = None;
                        self.install_progress = None;
                        self.install_preview = None;
                    } else if matches!(self.dialog, Some(ActiveDialog::TaskProgress)) {
                        self.dialog = None;
                        self.dialog_view = None;
                        self.dialog_drag = None;
                        self.task_progress = None;
                    }
                    // 重大故障（USVFS 映射失败、启动失败、内部异常等）自动进入安全模式并弹出警告。
                    if mossc_app::is_critical_failure_message(&msg) {
                        self.dispatch(AppCommand::EnterSafeMode { reason: msg }, window, cx);
                    }
                }
                AppEvent::SafeMode { reason } => {
                    self.enter_safe_mode_ui(reason, window, cx);
                }
                AppEvent::AgentChoices(choices) => {
                    self.agent_choices = choices;
                    self.open_agent_choices_dialog(window, cx);
                }
                AppEvent::OverwriteEntries { entries } => {
                    self.move_overwrite_checked = entries.iter().cloned().collect();
                    self.move_overwrite_entries = entries;
                    self.move_overwrite_target = None;
                    self.open_move_overwrite_dialog(window, cx);
                }
                AppEvent::MetaEditor { id, name, version, notes } => {
                    self.open_meta_dialog(id, name, version, notes, window, cx);
                }
                AppEvent::BatchMetaEditor { ids, version, notes } => {
                    self.open_batch_meta_dialog(ids, version, notes, window, cx);
                }
                AppEvent::ExecutableEditor(data) => {
                    self.open_exec_dialog(data, window, cx);
                }
                AppEvent::ModInfo(data) => {
                    self.open_mod_info_dialog(data, window, cx);
                }
                AppEvent::ProfileManager(data) => {
                    self.profile_manager = Some(data.clone());
                    if !matches!(self.dialog, Some(ActiveDialog::ProfileManager)) {
                        self.open_profile_manager_dialog(data, window, cx);
                    }
                }
                AppEvent::GameIniEditor(data) => {
                    self.open_game_ini_dialog(data, window, cx);
                }
                AppEvent::InstanceManager(data) => {
                    let open_dropdown = std::mem::take(&mut self.pending_instance_dropdown);
                    let open_dialog = std::mem::take(&mut self.pending_instance_dialog);
                    self.instance_manager = Some(data.clone());
                    if open_dropdown {
                        self.open_dropdown = Some(DropdownKind::Instance);
                        self.hover_summary = SummaryHover::None;
                    } else if open_dialog
                        && !matches!(self.dialog, Some(ActiveDialog::InstanceManager))
                    {
                        self.open_instance_manager_dialog(data, window, cx);
                    }
                }
                AppEvent::SaveInfo(data) => {
                    self.save_info_loading = false;
                    self.save_info = Some(data);
                }
                                AppEvent::OrderBackupList(data) => {
                    self.order_backup_list = Some(data.clone());
                    self.open_order_backup_dialog(data, window, cx);
                }
                AppEvent::Settings(data) => {
                    self.open_settings_dialog(data, window, cx);
                }
                AppEvent::DataPreview(data) => {
                    self.open_data_preview_dialog(data, window, cx);
                }
                AppEvent::InstallPreview(data) => {
                    // 解析完成：FOMOD 进入主题化分步向导；普通封装包跳过复杂预览，
                    // 无同名冲突直接进入进度条安装，有冲突则先弹出 替换/覆盖/新增 选择。
                    let same_source = self
                        .install_preview
                        .as_ref()
                        .is_some_and(|p| {
                            p.archive_name == data.archive_name && p.is_folder == data.is_folder
                        });
                    if !same_source {
                        self.fomod_step = 0;
                    }
                    let is_fomod = data.is_fomod;
                    let conflict = data.conflict_with.clone();
                    self.install_preview = Some(data);
                    if is_fomod {
                        self.open_fomod_wizard(window, cx);
                    } else if conflict.is_some() {
                        self.open_install_conflict_dialog(window, cx);
                    } else {
                        // 普通安装：先弹出命名弹窗确认模组名，再进入进度条安装。
                        self.open_install_name_dialog(InstallMode::New, window, cx);
                    }
                }
                AppEvent::InstallNameConflict { existing } => {
                    // 命名弹窗提交的名称与已有模组同名：不进入安装进度，改为冲突选择。
                    self.install_progress = None;
                    if let Some(preview) = self.install_preview.as_mut() {
                        preview.conflict_with = Some(existing);
                    }
                    self.open_install_conflict_dialog(window, cx);
                }
                AppEvent::ExplorerPicker(data) => {
                    self.explorer_selected_file = None;
                    self.explorer_picker = Some(data);
                    self.open_explorer_dialog(window, cx);
                }
                AppEvent::InstallProgress(progress) => {
                    self.install_progress = Some(progress);
                    self.open_install_progress_dialog(window, cx);
                }
                AppEvent::TaskProgress(progress) => {
                    self.task_progress = Some(progress);
                    self.open_task_progress_dialog(window, cx);
                }
                AppEvent::TaskProgressDone => {
                    self.task_progress = None;
                    if matches!(self.dialog, Some(ActiveDialog::TaskProgress)) {
                        self.dialog = None;
                        self.dialog_view = None;
                        self.dialog_drag = None;
                    }
                }
                AppEvent::ExtensionInstalled { kind, id, name: _ } => {
                    // 设置面板打开期间安装主题/语言后，立即刷新下拉项并选中新安装的包。
                    if matches!(self.dialog, Some(ActiveDialog::Settings)) {
                        match kind {
                            ExtensionKind::Theme => {
                                if let Some(state) = self.state.as_ref() {
                                    let items = theme_select_items(&state.themes);
                                    let label = theme_label_for_code(&id, &state.themes);
                                    self.inputs.settings_theme_select.update(cx, |s, cx| {
                                        s.set_items(SearchableVec::new(items), window, cx);
                                        s.set_selected_value(&label, window, cx);
                                    });
                                }
                            }
                            ExtensionKind::Language => {
                                if let Some(state) = self.state.as_ref() {
                                    let items = language_select_items(&state.languages);
                                    let label = language_label_for_code(&id, &state.languages);
                                    self.inputs.settings_language_select.update(cx, |s, cx| {
                                        s.set_items(SearchableVec::new(items), window, cx);
                                        s.set_selected_value(&label, window, cx);
                                    });
                                }
                            }
                            ExtensionKind::Plugin => {}
                        }
                    }
                }
                AppEvent::ModUpdateRunning(running) => {
                    self.mod_update_running = running;
                    if running {
                        self.start_poll_task(window, cx);
                    }
                }
                AppEvent::ModVersionUpdated { name, newest_version } => {
                    self.live_mod_versions
                        .insert(name.to_ascii_lowercase(), newest_version);
                    cx.notify();
                }
                AppEvent::DownloadInfo(data) => {
                    self.download_info = Some(data);
                    self.open_download_info_dialog(window, cx);
                }
                AppEvent::DownloadTasksUpdated { tasks, active } => {
                    // 下载进度/速度高频更新：只更新界面会话中的任务覆盖，不触碰共享状态快照，
                    // 不重建模组与插件列表视图。
                    self.live_download_tasks = Some(tasks);
                    self.live_downloads_active = Some(active);
                }
                AppEvent::DownloadTaskStarted { id: _ } => {
                    // 收到 N 网 nxm 下载链接：自动切换到下载页展示进度/速度/容量。
                    self.active_tab = MainTab::Downloads;
                }
                AppEvent::OpenNexusSettings => {
                    self.open_settings_nexus_next = true;
                    self.dispatch(AppCommand::LoadSettings, window, cx);
                }
                AppEvent::InstallFinished { name, file_count, is_fomod, mode } => {
                    self.dialog = None;
                    self.dialog_view = None;
                    self.dialog_drag = None;
                    self.install_preview = None;
                    self.install_progress = None;
                    self.fomod_step = 0;
                    self.explorer_picker = None;
                    self.explorer_selected_file = None;
                    let action = match mode {
                        InstallMode::New => "已新增并启用",
                        InstallMode::Replace => "已替换安装（保留原启停状态）",
                        InstallMode::Merge => "已覆盖合并（保留原启停状态）",
                    };
                    self.status_text = format!(
                        "已安装“{name}”（{file_count} 个文件{}），{action}",
                        if is_fomod { " · FOMOD" } else { "" }
                    );
                    self.status_is_error = false;
                    self.rebuild_views();
                }
                AppEvent::LaunchConfirm(preview) => {
                    self.open_launch_confirm(preview, window, cx);
                }
                AppEvent::LaunchPreparing(msg) => {
                    self.status_text = msg;
                    self.status_is_error = false;
                    self.open_dropdown = None;
                    self.start_launch_poll_task(window, cx);
                }
                AppEvent::LaunchStarted { pid, title, compat } => {
                    self.status_text = format!("已启动「{title}」（PID {pid}）｜ {compat}");
                    self.status_is_error = false;
                    self.open_dropdown = None;
                    self.launch_poll_task = None;
                    self.task_progress = None;
                    if matches!(self.dialog, Some(ActiveDialog::TaskProgress)) {
                        self.dialog = None;
                        self.dialog_view = None;
                        self.dialog_drag = None;
                    }
                    self.start_poll_task(window, cx);
                }
                AppEvent::LaunchFinished { code, message } => {
                    // 不在这里清空 poll_task：同一后台轮询循环继续运行（空闲时 600ms），
                    // 若清空句柄会在下次 LaunchStarted 时重复派生第二个轮询循环。
                    self.status_text = message.clone();
                    self.status_is_error = code != 0 && !mossc_app::is_benign_exit_code(code);
                    self.rebuild_views();
                    if mossc_app::is_fatal_exit_code(code)
                        || mossc_app::is_critical_failure_message(&message)
                    {
                        self.dispatch(
                            AppCommand::EnterSafeMode {
                                reason: format!(
                                    "受管进程发生重大故障（退出码 0x{code:08X}）：{message}"
                                ),
                            },
                            window,
                            cx,
                        );
                    }
                }
                AppEvent::LaunchMonitorFailed { message } => {
                    self.status_text = message;
                    self.status_is_error = true;
                    self.task_progress = None;
                    if matches!(self.dialog, Some(ActiveDialog::TaskProgress)) {
                        self.dialog = None;
                        self.dialog_view = None;
                        self.dialog_drag = None;
                    }
                    self.rebuild_views();
                }
                AppEvent::LaunchDiagnostics(text) => {
                    self.launch_diag_text = text;
                }
                AppEvent::DiagnosticsExported { path, .. } => {
                    self.last_diag_export = Some(path);
                }
                AppEvent::ModListExported { path, .. } => {
                    self.last_modlist_export = Some(path);
                }
            }
        }
        cx.notify();
    }

    /// 启动准备阶段的专用短周期轮询：准备期间约 30ms 推进一次非阻塞状态机，
    /// 完成/失败后 `state.launch_preparing` 变 false，本任务自动退出并清空句柄。
    pub(super) fn start_launch_poll_task(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.launch_poll_task.is_some() {
            return;
        }
        let weak = cx.entity().downgrade();
        let task = cx.spawn_in(window, async move |_, cx| {
            loop {
                let keep = weak.update_in(cx, |this, window, cx| {
                    if let Some(svc) = this.service.as_mut() {
                        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            svc.poll_launch_preparation()
                        }));
                        let events = match polled {
                            Ok(events) => events,
                            Err(_) => svc.handle_command(AppCommand::EnterSafeMode {
                                reason: "启动准备处理发生未捕获异常（panic），已自动进入安全模式"
                                    .to_owned(),
                            }),
                        };
                        if !events.is_empty() {
                            this.apply_events(events, window, cx);
                        }
                    }
                    let preparing = this
                        .state
                        .as_ref()
                        .is_some_and(|s| s.launch_preparing);
                    if !preparing {
                        this.launch_poll_task = None;
                        return None;
                    }
                    Some(30u64)
                });
                match keep {
                    Ok(Some(ms)) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(ms))
                            .await;
                    }
                    _ => break,
                }
            }
        });
        self.launch_poll_task = Some(task);
    }

    pub(super) fn start_poll_task(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.poll_task.is_some() {
            return;
        }
        let weak = cx.entity().downgrade();
        let task = cx.spawn_in(window, async move |_, cx| {
            loop {
                let keep = weak.update_in(cx, |this, window, cx| {
                    for url in crate::nxm_ipc::take_pending() {
                        this.dispatch(AppCommand::HandleNxmLink(url), window, cx);
                    }
                    if let Some(svc) = this.service.as_mut() {
                        // 后台事件轮询也做 panic 兜底：后台任务线程/解析异常不能让界面直接崩溃。
                        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let mut events = svc.poll_background_events();
                            events.extend(svc.poll_agent_bridge());
                            events
                        }));
                        let events = match polled {
                            Ok(events) => events,
                            Err(_) => svc.handle_command(AppCommand::EnterSafeMode {
                                reason: "后台任务处理发生未捕获异常（panic），已自动进入安全模式"
                                    .to_owned(),
                            }),
                        };
                        if !events.is_empty() {
                            this.apply_events(events, window, cx);
                        }
                    }
                    // 自适应轮询：后台任务/下载/运行/Agent 活跃连接等用 120ms 保证丝滑；
                    // Agent 已接入但按需断线等待重连、后台空闲时降到 600ms，
                    // 避免常驻已接入状态长期每 120ms 空转唤醒界面线程。
                    let agent_active = this
                        .service
                        .as_ref()
                        .is_some_and(|svc| svc.agent_has_active_client());
                    let busy = agent_active
                        || this.mod_update_running
                        || this.state.as_ref().is_some_and(|s| {
                            !s.safe_mode
                                && (s.phase.is_running()
                                    || s.background_jobs > 0
                                    || this
                                        .live_downloads_active
                                        .unwrap_or(s.downloads_active)
                                        > 0
                                    || matches!(s.nexus_link_status, mossc_app::NexusLinkStatus::Checking))
                        });
                    let agent_disabled = matches!(
                        this.state.as_ref().map(|s| &s.agent_link_status),
                        Some(mossc_app::AgentLinkStatus::Disabled)
                    );
                    // Agent 通道处于 Waiting（等待外部连接）时必须保持低频轮询；
                    // 仅在 Agent 已禁用、无 N 网监听且不忙时结束轮询任务。
                    if !busy && !crate::nxm_ipc::is_listener_active() && agent_disabled {
                        this.poll_task = None;
                        return None;
                    }
                    Some(if busy { 120u64 } else { 600u64 })
                });
                match keep {
                    Ok(Some(ms)) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(ms))
                            .await;
                    }
                    _ => break,
                }
            }
        });
        self.poll_task = Some(task);
    }

    // ───────────────────────── 模组/插件操作 ─────────────────────────

    pub(crate) fn toggle_mod(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::ToggleMod(id), window, cx);
    }

    pub(crate) fn toggle_separator(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::ToggleSeparator(id), window, cx);
    }

    /// 强制将某个分组符设为折叠 / 展开（状态已一致时不重复派发）。
    pub(crate) fn set_separator_collapsed(
        &mut self,
        id: i64,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .state
            .as_ref()
            .and_then(|s| s.mods.iter().find(|m| m.id == id))
            .map(|m| m.collapsed);
        if current.is_some_and(|c| c != collapsed) {
            self.dispatch(AppCommand::ToggleSeparator(id), window, cx);
        }
    }

    pub(crate) fn toggle_plugin(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(AppCommand::TogglePlugin(name.to_owned()), window, cx);
    }

    }
