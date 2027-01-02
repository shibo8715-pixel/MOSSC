//! 外部 Agent 接入：连接外部 Agent、本地回环桥接、提示词与消息轮询、调用记录与诊断 JSON。

use super::*;
use super::helpers::*;

impl AppService {
    pub(super) fn cmd_connect_agent(&mut self, id: String) -> Result<Vec<AppEvent>, AppError> {
        // 通用接入：不依赖任何特定 Agent 软件，只生成并复制标准接入提示词。
        if id == GENERIC_AGENT_CHOICE_ID {
            self.prepare_agent_link("generic", DEFAULT_AGENT_NAME, "generic", "clipboard", "")?;
            let msg = "已复制通用接入提示词：打开任意 Agent（建议使用工作模式或新任务），按 Ctrl+V 粘贴并发送即可。";
            self.push_recent_message(format!("通用 Agent 接入提示词已复制到剪贴板（127.0.0.1:{}）", self.agent.bridge.as_ref().map(|b| b.port()).unwrap_or(0)));
            return Ok(self.ok_state(msg));
        }
        let discovered = crate::agent_discovery::discover_agents(&self.manager_root);
        let found = discovered
            .into_iter()
            .find(|a| a.choice.id == id)
            .ok_or_else(|| AppError("所选 Agent 已不可用，请重新扫描".into()))?;
        let kind_code = match found.choice.kind {
            AgentKind::Application => "application",
            AgentKind::Cli => "cli",
        };
        let launch_code = match &found.launch {
            AgentLaunch::Application => "application",
            AgentLaunch::Cli { .. } => "cli",
        };
        let prompt_path = self.prepare_agent_link(
            &found.choice.id,
            &found.choice.name,
            kind_code,
            launch_code,
            &found.choice.command,
        )?;
        let short_prompt = self.agent_short_prompt(&prompt_path);
        match &found.launch {
            AgentLaunch::Cli { prompt_args } => {
                let args: Vec<String> = prompt_args
                    .iter()
                    .map(|a| a.replace("{prompt}", &short_prompt))
                    .collect();
                let ext = Path::new(&found.choice.command)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default();
                let mut cmd = if matches!(ext.as_str(), "cmd" | "bat") {
                    let mut c = Command::new("cmd");
                    c.arg("/C").arg(&found.choice.command);
                    c.args(&args);
                    c
                } else if ext == "ps1" {
                    let mut c = Command::new("powershell");
                    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                        .arg(&found.choice.command)
                        .args(&args);
                    c
                } else {
                    let mut c = Command::new(&found.choice.command);
                    c.args(&args);
                    c
                };
                cmd.current_dir(&self.manager_root);
                crate::platform::hide_console(&mut cmd);
                match cmd.spawn() {
                    Ok(child) => {
                        let pid = child.id();
                        self.push_recent_message(format!(
                            "已启动 Agent「{}」（PID {pid}）并写入接入提示词",
                            found.choice.name
                        ));
                        Ok(self.ok_state(format!(
                            "已启动 Agent「{}」（PID {pid}）并自动配置链接，等待其接入…",
                            found.choice.name
                        )))
                    }
                    Err(e) => Err(AppError(format!(
                        "启动 Agent「{}」失败：{e}（接入提示词已保存）",
                        found.choice.name
                    ))),
                }
            }
            AgentLaunch::Application => {
                let mut cmd = Command::new(&found.choice.command);
                match spawn_gui_agent(&mut cmd, &found.choice.command) {
                    Ok(child) => {
                        let pid = child.id();
                        self.push_recent_message(format!(
                            "已唤醒外部 Agent「{}」（PID {pid}），接入提示词已复制到剪贴板",
                            found.choice.name
                        ));
                        Ok(self.ok_state(format!(
                            "已唤醒「{}」并复制接入提示词：请切换到工作模式/新任务，按 Ctrl+V 粘贴发送，然后等待接入…",
                            found.choice.name
                        )))
                    }
                    Err(e) => Err(AppError(format!(
                        "唤醒 Agent「{}」失败：{e}（接入提示词已生成并复制到剪贴板）",
                        found.choice.name
                    ))),
                }
            }
        }
    }

    /// 启动本地通道、把接入提示词写入 `cache/agent_connect_prompt.txt` 并记录连接配置。
    /// 返回提示词文件路径；调用方后续负责启动软件（通用接入不启动任何软件）。
    pub(super) fn prepare_agent_link(
        &mut self,
        agent_id: &str,
        agent_name: &str,
        kind_code: &str,
        launch_code: &str,
        command: &str,
    ) -> Result<PathBuf, AppError> {
        if !self.start_agent_bridge() {
            return Err(AppError(
                "无法启动本地 Agent 通道，请检查数据根 cache 目录是否可写".into(),
            ));
        }
        let prompt = self.agent_connect_prompt(agent_name);
        let cache_dir = self.manager_root.join("cache");
        fs::create_dir_all(&cache_dir)
            .map_err(|e| AppError(format!("创建 Agent 缓存目录失败：{e}")))?;
        let prompt_path = cache_dir.join("agent_connect_prompt.txt");
        AtomicStore::save(&prompt_path, prompt.as_bytes())
            .map_err(|e| AppError(format!("写入 Agent 提示词失败：{e}")))?;
        let endpoint_path = self.manager_root.join(agent::AGENT_ENDPOINT_REL_PATH);
        let config_path = cache_dir.join("agent_link.json");
        let link_config = format!(
            "{{\"agent_id\":{},\"agent_name\":{},\"kind\":{},\"launch\":{},\"command\":{},\"prompt_path\":{},\"endpoint_path\":{},\"configured_at\":{}}}\n",
            agent::json_string(agent_id),
            agent::json_string(agent_name),
            agent::json_string(kind_code),
            agent::json_string(launch_code),
            agent::json_string(command),
            agent::json_string(&prompt_path.display().to_string().replace('\\', "/")),
            agent::json_string(&endpoint_path.display().to_string().replace('\\', "/")),
            unix_seconds_now(),
        );
        AtomicStore::save(&config_path, link_config.as_bytes())
            .map_err(|e| AppError(format!("写入 Agent 连接配置失败：{e}")))?;
        self.agent.name = agent_name.to_owned();
        self.state_mut().agent_name = self.agent.name.clone();
        self.agent.linked_agent = None;
        self.agent.link_status = AgentLinkStatus::Waiting;
        self.state_mut().agent_link_status = AgentLinkStatus::Waiting;
        self.state_mut().agent_port = self.agent.bridge.as_ref().map(|b| b.port());
        Ok(prompt_path)
    }

    // ───────────────────────── 本地 Agent 控制通道 ─────────────────────────

    /// 启动本地 Agent 通道（仅 127.0.0.1）。可用环境变量 `MOSSC_AGENT_DISABLED=1` 关闭。
    pub fn start_agent_bridge(&mut self) -> bool {
        if self.agent.bridge.is_some() {
            return true;
        }
        let disabled = std::env::var("MOSSC_AGENT_DISABLED")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        if disabled {
            self.agent.link_status = AgentLinkStatus::Disabled;
            self.state_mut().agent_link_status = AgentLinkStatus::Disabled;
            return false;
        }
        match AgentBridge::start(&self.manager_root, DEFAULT_AGENT_NAME) {
            Ok(bridge) => {
                let port = bridge.port();
                self.agent.bridge = Some(bridge);
                self.agent.link_status = AgentLinkStatus::Waiting;
                self.agent.linked_agent = None;
                self.agent.name = DEFAULT_AGENT_NAME.to_owned();
                self.state_mut().agent_link_status = AgentLinkStatus::Waiting;
                self.state_mut().agent_name = self.agent.name.clone();
                self.state_mut().agent_port = Some(port);
                self.push_recent_message(format!("Agent 本地通道已启动：127.0.0.1:{port}"));
                true
            }
            Err(e) => {
                self.agent.link_status = AgentLinkStatus::Disabled;
                self.state_mut().agent_link_status = AgentLinkStatus::Disabled;
                self.state_mut().agent_port = None;
                let msg = format!("Agent 本地通道启动失败：{e}");
                self.load_warnings.push(msg.clone());
                self.push_recent_message(msg);
                false
            }
        }
    }

    /// 当前 Agent 接入提示词全文（由服务层读取提示词文件，界面层不直接触达文件系统）。
    pub fn agent_prompt_text(&self) -> Option<String> {
        let path = self
            .manager_root
            .join("cache")
            .join("agent_connect_prompt.txt");
        fs::read_to_string(path).ok()
    }

    /// 当前 Agent 通道端口（测试/诊断用）。
    pub fn agent_bridge_port(&self) -> Option<u16> {
        self.agent.bridge.as_ref().map(|b| b.port())
    }

    /// 当前是否真的有外部 Agent 的 TCP 连接在线（用于 UI 自适应轮询频率）。
    /// 与展示状态不同：已接入但按需断线等待重连时为 false，避免长期 120ms 空转。
    pub fn agent_has_active_client(&self) -> bool {
        !self.agent.clients.is_empty()
    }

    /// 根据管理器当前实际界面语言选择 Agent 接入提示词模板（简体中文 / 俄语 / 英语兜底）。
    pub(super) fn agent_prompt_language(&self) -> &'static str {
        let mut code = self.state.language.trim().to_ascii_lowercase();
        if code.is_empty() || code == "auto" {
            code = effective_language_from_setting(&self.settings.language, &self.state.languages)
                .to_ascii_lowercase();
        }
        let package_name = self
            .state
            .languages
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(self.state.language.trim()))
            .map(|p| p.name.to_lowercase())
            .unwrap_or_default();
        let is_ru = code == "ru"
            || code.starts_with("ru-")
            || code.starts_with("ru_")
            || code.contains("russ")
            || code.contains("рус")
            || package_name.contains("russ")
            || package_name.contains("рус");
        if is_ru {
            return "ru";
        }
        let is_zh = code.starts_with("zh")
            || code.contains("chinese")
            || code.contains("中文")
            || package_name.contains("chinese")
            || package_name.contains("中文");
        if is_zh {
            return "zh";
        }
        "en"
    }

    /// 传给豆包深链 / CLI 的一行提示词：只要求读取提示词文件并完成握手，不做任何数据检查。
    pub(super) fn agent_short_prompt(&self, prompt_path: &Path) -> String {
        let path = prompt_path.display();
        match self.agent_prompt_language() {
            "zh" => format!(
                "请读取 {path}，只完成 MOSSC 本地通道握手，然后等待我的指令；不要检查或修改任何数据。"
            ),
            "ru" => format!(
                "Прочитай {path}, выполни только рукопожатие с локальным каналом MOSSC, затем жди моих указаний. Не проверяй и не изменяй никакие данные."
            ),
            _ => format!(
                "Read {path} and only complete the MOSSC local channel handshake, then wait for my instructions. Do not inspect or modify any data."
            ),
        }
    }

    /// 生成用于外部 Agent 接入的简短提示词（写入缓存文件，并供豆包深链 / CLI 使用）。
    /// 首次接入只做握手并等待用户指令，避免启动时自动扫描模组/插件/日志而拖慢接管。
    /// 提示词按管理器当前语言生成（zh / ru / en），并直接给出 port 与 token，省去再次读取端点文件。
    pub fn agent_connect_prompt(&self, agent_name: &str) -> String {
        let root = self.manager_root.display().to_string().replace('\\', "/");
        let endpoint_full = self.manager_root.join(crate::agent::AGENT_ENDPOINT_REL_PATH);
        let endpoint = endpoint_full.display().to_string();
        let port = self.agent_bridge_port().unwrap_or(0);
        let token = self.agent.bridge
            .as_ref()
            .map(|b| b.token().to_owned())
            .unwrap_or_default();
        let hello = format!(
            "{{\"op\":\"hello\",\"token\":\"{token}\",\"agent_name\":{}}}",
            crate::agent::json_string(agent_name)
        );
        match self.agent_prompt_language() {
            "zh" => format!(
                r#"你是接入 MOSSC 模组管理器的 AI Agent「{agent_name}」。

用户已手动连接并开启本地通道，授权你接管软件数据（协议 v2，全量接管模式）。

连接信息（仅本机回环 127.0.0.1）：
- port: {port}
- token: {token}
- 端点文件（备用）：{endpoint}
- 数据根：{root}

请执行以下步骤：
1. 用 TCP 连接 127.0.0.1:{port}。
2. 发送一行 JSON：{hello}
3. 收到 ok 后先回复“已接入 MOSSC，等待你的指令。”，不要主动扫描或修改数据，等待用户指令后再操作。

之后按用户要求使用 JSON Lines 协议（每行一个 JSON，均带 token）：
- state：状态摘要（模组/插件/警告/诊断，附 revision）
- snapshot：全量数据快照（设置、扩展、可执行程序、下载、存档等）
- diagnostics：诊断与最近日志
- command：完整业务命令，包括 refresh / toggle_mod / set_mods_enabled / move_mod / move_mods / move_mods_to_group / create_mod / create_separator / rename_mod / uninstall_mods / toggle_plugin / set_plugins_enabled / move_plugin / move_plugins / set_plugin_optional / save_meta / switch_profile / create_profile / create_instance / preview_install / confirm_install / extract_bsa / pack_bsa / backup_saves / restore_save_backup / delete_save / set_theme / set_language / run_tool_plugin / enter_safe_mode / exit_safe_mode 等
- batch：{{"op":"batch","requests":[{{"command":"..."}}, ...]}} 一次批量执行多条命令并返回 results，适合高速排序与批量启停
- fs：受控文件操作（action = list / read / write / mkdir / delete / move / copy / stat；root = data 或 app；仅允许根目录内相对路径），可用于创建模组文件与工具插件目录/plugin.toml

收到 hello ok 后只需等待用户指令；除非用户明确要求，不要主动操作数据。"#
            ),
            "ru" => format!(
                r#"Ты — AI-агент «{agent_name}», подключающийся к менеджеру модов MOSSC.

Пользователь вручную открыл локальный канал и разрешил тебе управлять данными программы (протокол v2, полный доступ).

Параметры подключения (только локальный интерфейс 127.0.0.1):
- port: {port}
- token: {token}
- файл конечной точки (запасной): {endpoint}
- корень данных: {root}

Выполни следующие шаги:
1. Подключись по TCP к 127.0.0.1:{port}.
2. Отправь одну JSON-строку: {hello}
3. После ответа ok сначала ответь «Подключение к MOSSC выполнено, жду ваших указаний.», не сканируй и не изменяй данные без указания пользователя.

Далее по запросу пользователя используй протокол JSON Lines (один JSON на строку, всегда с token):
- state / snapshot / diagnostics — состояние, полный снимок данных и диагностика
- command — полный набор бизнес-команд (моды, плагины, профили, установка, BSA, загрузки, сохранения, инструменты, настройки и т.д.)
- batch — {{"op":"batch","requests":[...]}} для быстрого пакетного выполнения команд
- fs — управляемые файловые операции list / read / write / mkdir / delete / move / copy / stat в корне data или app (только относительные пути внутри корня)

После hello просто жди инструкций пользователя; не изменяй данные самостоятельно."#
            ),
            _ => format!(
                r#"You are the AI agent "{agent_name}" connecting to the MOSSC mod manager.

The user has manually connected this local channel and authorized you to take over the software's data (protocol v2, full access mode).

Connection details (local loopback 127.0.0.1 only):
- port: {port}
- token: {token}
- endpoint file (fallback): {endpoint}
- data root: {root}

Do the following:
1. Connect via TCP to 127.0.0.1:{port}.
2. Send one JSON line: {hello}
3. After receiving ok, reply only: "Connected to MOSSC, waiting for your instructions." Do not scan or modify data until the user asks.

When the user gives a task, use the JSON Lines protocol (one JSON per line, always with token):
- state / snapshot / diagnostics: status, full data snapshot, and diagnostics/logs
- command: full business commands (mods, plugins, profiles, instances, install/FOMOD, BSA, downloads/updates, saves, tools, settings, etc.)
- batch: {{"op":"batch","requests":[...]}} to run multiple commands in one pass for fast sorting and bulk toggles
- fs: controlled file operations list / read / write / mkdir / delete / move / copy / stat under root data or app using relative paths only

Wait for user instructions after hello; do not modify data on your own."#
            ),
        }
    }

    /// 轮询 Agent 通道消息并处理请求（由 GUI 轮询任务调用，也可在测试中直接调用）。
    /// 每轮最多处理 64 条消息，避免 Agent 洪泛请求长时间占用界面线程；剩余消息留到下一轮。
    pub fn poll_agent_bridge(&mut self) -> Vec<AppEvent> {
        const MAX_MESSAGES_PER_POLL: usize = 64;
        let Some(bridge) = self.agent.bridge.as_ref() else {
            return Vec::new();
        };
        let token = bridge.token().to_owned();
        let before_status = self.agent.link_status.clone();
        let before_name = self.agent.name.clone();
        let mut messages = Vec::new();
        while messages.len() < MAX_MESSAGES_PER_POLL {
            match bridge.try_recv() {
                Ok(msg) => messages.push(msg),
                Err(_) => break,
            }
        }
        if messages.is_empty() {
            return Vec::new();
        }
        let mut events = Vec::new();
        for msg in messages {
            match msg {
                AgentMessage::Request {
                    conn_id,
                    parsed,
                    reply,
                } => {
                    let (response, mut cmd_events) =
                        self.handle_agent_parsed_line(conn_id, parsed, &token);
                    let _ = reply.send(response);
                    events.append(&mut cmd_events);
                }
                AgentMessage::Closed { conn_id } => {
                    if let Some(closed_name) = self.agent.clients.remove(&conn_id) {
                        let next_client = self.agent.clients
                            .iter()
                            .next()
                            .map(|(_, n)| n.clone());
                        self.agent.link_status = match next_client {
                            Some(name) => AgentLinkStatus::Connected(name),
                            // 外部 Agent 可能握手后按需断开/重连：已成功 hello 的接入状态保留，
                            // 通道继续监听，不再退回“等待连接”。
                            None => match self.agent.linked_agent.clone() {
                                Some(name) => AgentLinkStatus::Connected(name),
                                None => AgentLinkStatus::Waiting,
                            },
                        };
                        if self.agent.clients.is_empty() && self.agent.linked_agent.is_some() {
                            self.push_recent_message(format!(
                                "Agent「{closed_name}」连接已断开，保留已接入状态，通道继续监听"
                            ));
                        } else {
                            self.push_recent_message("Agent 连接已断开，等待重新连接".into());
                        }
                    }
                }
            }
        }
        if self.agent.link_status != before_status || self.agent.name != before_name {
            self.state_mut().agent_link_status = self.agent.link_status.clone();
            self.state_mut().agent_name = self.agent.name.clone();
            self.state_mut().agent_port = self.agent.bridge.as_ref().map(|b| b.port());
            events.push(AppEvent::StateUpdated(self.state.clone()));
        }
        events
    }

    pub(super) fn handle_agent_parsed_line(
        &mut self,
        conn_id: u64,
        parsed: Result<crate::download::JsonValue, String>,
        token: &str,
    ) -> (String, Vec<AppEvent>) {
        let req = match parsed {
            Ok(v) => v,
            Err(e) => {
                return (
                    agent_error_json(&format!("JSON 解析失败：{e}")),
                    Vec::new(),
                )
            }
        };
        let provided = req.get("token").and_then(|v| v.as_str()).unwrap_or("");
        if provided != token {
            return (agent_error_json("令牌无效或缺失"), Vec::new());
        }
        self.dispatch_agent_request(conn_id, &req, token, false)
    }

    fn dispatch_agent_request(
        &mut self,
        conn_id: u64,
        req: &crate::download::JsonValue,
        _token: &str,
        in_batch: bool,
    ) -> (String, Vec<AppEvent>) {
        let op = req
            .get("op")
            .and_then(|v| v.as_str())
            .unwrap_or(if req.get("command").is_some() { "command" } else { "" });
        match op {
            "hello" => {
                let name = req
                    .get("agent_name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_AGENT_NAME);
                let name: String = name.chars().take(48).collect();
                self.agent.clients.insert(conn_id, name.clone());
                self.agent.linked_agent = Some(name.clone());
                self.agent.name = name.clone();
                self.agent.link_status = AgentLinkStatus::Connected(name.clone());
                self.push_recent_message(format!("Agent 已连接：{name}"));
                let endpoint = self.manager_root.join(crate::agent::AGENT_ENDPOINT_REL_PATH);
                let resp = format!(
                    "{{\"ok\":true,\"app\":\"MOSSC\",\"protocol\":{AGENT_PROTOCOL_VERSION},\"version\":{},\"agent_name\":{},\"profile\":{},\"data_root\":{},\"endpoint\":{},\"access\":\"full\",\"revision\":{},\"capabilities\":[\"ping\",\"state\",\"snapshot\",\"diagnostics\",\"command\",\"batch\",\"fs\"]}}",
                    agent::json_string(crate::VERSION),
                    agent::json_string(&name),
                    agent::json_string(&self.profile_name),
                    agent::json_string(&self.manager_root.display().to_string().replace('\\', "/")),
                    agent::json_string(&endpoint.display().to_string().replace('\\', "/")),
                    self.agent.revision,
                );
                (resp, Vec::new())
            }
            "ping" => (
                format!(
                    "{{\"ok\":true,\"pong\":true,\"time\":{},\"revision\":{}}}",
                    unix_seconds_now(),
                    self.agent.revision
                ),
                Vec::new(),
            ),
            "state" => (
                agent::state_json_with_revision(&self.state, self.agent.revision),
                Vec::new(),
            ),
            "snapshot" => (self.agent_snapshot_json(), Vec::new()),
            "diagnostics" => (self.agent_diagnostics_json(), Vec::new()),
            "command" | "cmd" => self.run_agent_command(req),
            "batch" if !in_batch => self.run_agent_batch(req),
            "batch" => (
                agent_error_json("batch 不能嵌套在 batch 内"),
                Vec::new(),
            ),
            "fs" => match self.handle_agent_fs(req) {
                Ok(resp) => (resp, Vec::new()),
                Err(e) => (agent_error_json(&e), Vec::new()),
            },
            "" => (agent_error_json("缺少 op 字段"), Vec::new()),
            other => (agent_error_json(&format!("不支持的 op：{other}")), Vec::new()),
        }
    }

    fn run_agent_command(
        &mut self,
        req: &crate::download::JsonValue,
    ) -> (String, Vec<AppEvent>) {
        let cmd = match agent_command_from_json(req) {
            Ok(cmd) => cmd,
            Err(e) => return (agent_error_json(&e), Vec::new()),
        };
        // 与界面派发一致：单条命令若发生未捕获 panic，自动进入安全模式而不让整个软件崩溃。
        let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.handle_command(cmd)
        }));
        let events = match handled {
            Ok(events) => events,
            Err(_) => self.handle_command(AppCommand::EnterSafeMode {
                reason: "Agent 命令发生未捕获异常（panic），已自动进入安全模式".to_owned(),
            }),
        };
        self.agent.revision = self.agent.revision.wrapping_add(1);
        let response = self.agent_command_response_json(&events);
        (response, events)
    }

    fn run_agent_batch(
        &mut self,
        req: &crate::download::JsonValue,
    ) -> (String, Vec<AppEvent>) {
        let Some(items) = req.get("requests").and_then(|v| v.as_array()) else {
            return (agent_error_json("缺少数组字段 requests"), Vec::new());
        };
        let token = self
            .agent
            .bridge
            .as_ref()
            .map(|b| b.token().to_owned())
            .unwrap_or_default();
        let mut results = Vec::with_capacity(items.len());
        let mut events = Vec::new();
        for item in items {
            let (response, mut item_events) =
                self.dispatch_agent_request(0, item, &token, true);
            events.append(&mut item_events);
            let id_prefix = match item.get("id") {
                Some(crate::download::JsonValue::Number(n)) => format!("\"id\":{n},"),
                Some(crate::download::JsonValue::Str(s)) => {
                    format!("\"id\":{},", agent::json_string(s))
                }
                Some(crate::download::JsonValue::Bool(b)) => format!("\"id\":{b},"),
                _ => String::new(),
            };
            results.push(format!("{{{id_prefix}\"response\":{response}}}"));
        }
        // 多条命令可能各产生一次 StateUpdated；批量只保留最后一个最终状态，
        // 让界面只做一次状态应用/重绘（其余状态/安装/启动等事件原样保留）。
        let mut compact_events = Vec::with_capacity(events.len());
        let mut last_state = None;
        for ev in events {
            if matches!(ev, AppEvent::StateUpdated(_)) {
                last_state = Some(ev);
            } else {
                compact_events.push(ev);
            }
        }
        if let Some(ev) = last_state {
            compact_events.push(ev);
        }
        (
            format!(
                "{{\"ok\":true,\"revision\":{},\"results\":[{}]}}",
                self.agent.revision,
                results.join(",")
            ),
            compact_events,
        )
    }

    pub(super) fn agent_command_response_json(&self, events: &[AppEvent]) -> String {
        let mut messages: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        for ev in events {
            match ev {
                AppEvent::Status(msg)=> messages.push(agent::json_string(msg)),
                AppEvent::Error(msg) => errors.push(agent::json_string(msg)),
                _ => {}
            }
        }
        format!(
            "{{\"ok\":{},\"revision\":{},\"messages\":[{}],\"errors\":[{}],\"state\":{{\"profile\":{},\"phase\":{},\"safe_mode\":{},\"mods\":{},\"plugins\":{},\"warnings\":{}}}}}",
            errors.is_empty(),
            self.agent.revision,
            messages.join(","),
            errors.join(","),
            agent::json_string(&self.state.profile_name),
            agent::json_string(match self.state.phase {
                Phase::Editing => "editing",
                Phase::Running => "running",
            }),
            self.state.safe_mode,
            self.state.mods.len(),
            self.state.plugins.len(),
            self.state.warning_count,
        )
    }

    pub(super) fn agent_snapshot_json(&mut self) -> String {
        let key = (self.agent.revision, self.agent.state_version);
        if let Some((revision, state_version, cached)) = &self.agent.snapshot_cache {
            if (*revision, *state_version) == key {
                return cached.clone();
            }
        }
        let out = self.build_agent_snapshot_json();
        self.agent
            .snapshot_cache
            .replace((key.0, key.1, out.clone()));
        out
    }

    fn build_agent_snapshot_json(&self) -> String {
        let state = &self.state;
        let files = |rows: &[FileRow]| {
            rows.iter()
                .map(|r| {
                    format!(
                        "{{\"name\":{},\"detail\":{},\"is_dir\":{},\"size\":{}}}",
                        agent::json_string(&r.name),
                        agent::json_string(&r.detail),
                        r.is_dir,
                        r.size
                    )
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        let tasks = state
            .download_tasks
            .iter()
            .map(|t| {
                let phase = match t.phase {
                    DownloadPhase::Queued => "queued",
                    DownloadPhase::Resolving => "resolving",
                    DownloadPhase::Downloading => "downloading",
                    DownloadPhase::Merging => "merging",
                    DownloadPhase::Completed => "completed",
                    DownloadPhase::Failed => "failed",
                    DownloadPhase::Canceled => "canceled",
                };
                format!(
                    "{{\"id\":{},\"mod_id\":{},\"file_id\":{},\"mod_name\":{},\"file_name\":{},\"version\":{},\"phase\":{},\"downloaded\":{},\"total\":{},\"speed_bps\":{},\"connections\":{},\"link_count\":{},\"error\":{},\"done\":{},\"succeeded\":{}}}",
                    t.id,
                    t.mod_id,
                    t.file_id,
                    agent::json_string(&t.mod_name),
                    agent::json_string(&t.file_name),
                    agent::json_opt_string(t.version.as_deref()),
                    agent::json_string(phase),
                    t.downloaded,
                    t.total,
                    t.speed_bps,
                    t.connections,
                    t.link_count,
                    agent::json_opt_string(t.error.as_deref()),
                    t.done,
                    t.succeeded
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let executables = state
            .executables
            .iter()
            .map(|e| {
                format!(
                    "{{\"id\":{},\"title\":{},\"binary\":{},\"arguments\":{},\"working_directory\":{},\"icon_path\":{}}}",
                    e.id,
                    agent::json_string(&e.title),
                    agent::json_string(&e.binary),
                    agent::json_string(&e.arguments),
                    agent::json_string(&e.working_directory),
                    agent::json_opt_string(e.icon_path.as_deref())
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let themes = state
            .themes
            .iter()
            .map(|p| {
                format!(
                    "{{\"id\":{},\"name\":{},\"base\":{},\"colors\":{},\"file_path\":{}}}",
                    agent::json_string(&p.id),
                    agent::json_string(&p.name),
                    agent::json_string(&p.base),
                    p.colors.len(),
                    agent::json_string(&p.file_path)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let languages = state
            .languages
            .iter()
            .map(|p| {
                format!(
                    "{{\"id\":{},\"name\":{},\"translations\":{},\"file_path\":{}}}",
                    agent::json_string(&p.id),
                    agent::json_string(&p.name),
                    p.translations.len(),
                    agent::json_string(&p.file_path)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let tool_plugins = state
            .tool_plugins
            .iter()
            .map(|p| {
                format!(
                    "{{\"id\":{},\"name\":{},\"version\":{},\"author\":{},\"description\":{},\"button\":{},\"runtime\":{},\"entry\":{},\"dir\":{}}}",
                    agent::json_string(&p.id),
                    agent::json_string(&p.name),
                    agent::json_string(&p.version),
                    agent::json_string(&p.author),
                    agent::json_string(&p.description),
                    agent::json_string(&p.button),
                    agent::json_string(&p.runtime),
                    agent::json_string(&p.entry),
                    agent::json_string(&p.dir)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let download_meta = state
            .download_meta
            .iter()
            .map(|(name, meta)| {
                format!(
                    "{{\"name\":{},\"url\":{},\"mod_id\":{},\"mod_name\":{},\"author\":{},\"version\":{}}}",
                    agent::json_string(name),
                    agent::json_opt_string(meta.url.as_deref()),
                    agent::json_opt_string(meta.mod_id.as_deref()),
                    agent::json_opt_string(meta.mod_name.as_deref()),
                    agent::json_opt_string(meta.author.as_deref()),
                    agent::json_opt_string(meta.version.as_deref())
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let custom_overwrites = state
            .custom_overwrites
            .iter()
            .map(|(k, v)| format!("{}:{}", agent::json_string(k), agent::json_string(v)))
            .collect::<Vec<_>>()
            .join(",");
        let state_json = agent::state_json_with_revision(state, self.agent.revision);
        format!(
            "{{\"ok\":true,\"revision\":{},\"data_root\":{},\"app_root\":{},\"state\":{state_json},\"settings\":{{\"theme\":{},\"language\":{},\"show_download_details\":{},\"compact_download_list\":{},\"collapse_separators_on_start\":{},\"show_unmanaged_mods\":{},\"show_dirty_plugin_flags\":{},\"nexus_username\":{},\"nexus_api_key_configured\":{},\"custom_overwrites\":{{{custom_overwrites}}}}},\"profiles\":{},\"executables\":[{executables}],\"downloads\":[{}],\"download_tasks\":[{tasks}],\"download_meta\":[{download_meta}],\"saves\":[{}],\"save_backups\":[{}],\"data_entries\":[{}],\"themes\":[{themes}],\"languages\":[{languages}],\"tool_plugins\":[{tool_plugins}]}}",
            self.agent.revision,
            agent::json_string(&state.data_root.display().to_string().replace('\\', "/")),
            agent::json_string(&self.app_root.display().to_string().replace('\\', "/")),
            agent::json_string(&state.theme),
            agent::json_string(&state.language),
            state.show_download_details,
            state.compact_download_list,
            state.collapse_separators_on_start,
            state.show_unmanaged_mods,
            state.show_dirty_plugin_flags,
            agent::json_string(&state.nexus_username),
            state.nexus_api_key_configured,
            agent::json_string_array(&state.profiles),
            files(&state.downloads),
            files(&state.saves),
            files(&state.save_backups),
            files(&state.data_entries),
        )
    }

    pub(super) fn agent_diagnostics_json(&self) -> String {
        let logs_dir = self.logs_dir();
        let logs = collect_recent_log_tails(&logs_dir);
        let log_entries = logs
            .iter()
            .map(|(name, size, tail)| {
                format!(
                    "{{\"name\":{},\"bytes\":{size},\"tail\":{}}}",
                    agent::json_string(name),
                    agent::json_string(tail)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let recent = agent::json_string_array(&self.recent_messages);
        format!(
            "{{\"ok\":true,\"generated_at\":{},\"app_version\":{},\"profile\":{},\"phase\":{},\"safe_mode\":{},\"safe_mode_reason\":{},\"warning_count\":{},\"warnings\":{},\"diagnostics\":{},\"recent_messages\":{recent},\"logs_dir\":{},\"logs\":[{log_entries}]}}",
            unix_seconds_now(),
            agent::json_string(crate::VERSION),
            agent::json_string(&self.profile_name),
            agent::json_string(match self.state.phase {
                Phase::Editing => "editing",
                Phase::Running => "running",
            }),
            self.state.safe_mode,
            agent::json_string(&self.state.safe_mode_reason),
            self.state.warning_count,
            agent::json_string_array(&self.state.warnings),
            agent::json_string_array(&self.state.diagnostics),
            agent::json_string(&logs_dir.display().to_string().replace('\\', "/")),
        )
    }

    pub(crate) fn push_recent_message(&mut self, msg: String) {
        if self.recent_messages.len() >= 120 {
            let overflow = self.recent_messages.len() - 119;
            self.recent_messages.drain(0..overflow);
        }
        self.recent_messages
            .push(format!("[{}] {msg}", unix_seconds_now()));
    }

    pub(super) fn record_recent_events(&mut self, events: &[AppEvent]) {
        for ev in events {
            match ev {
                AppEvent::Error(msg) => {
                    self.push_recent_message(format!("错误：{msg}"));
                }
                AppEvent::SafeMode { reason } => {
                    self.push_recent_message(format!("安全模式：{reason}"));
                }
                AppEvent::Status(msg)
                    if msg.contains("失败") || msg.contains("错误") || msg.contains("异常") =>
                {
                    self.push_recent_message(format!("状态：{msg}"));
                }
                _ => {}
            }
        }
    }
}
