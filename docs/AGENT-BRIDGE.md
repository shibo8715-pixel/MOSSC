# MOSSC 本地 Agent 通道

MOSSC 提供与 Agent 厂商无关的本地回环通道：用户**在软件内手动连接外部 Agent 后**，通道才会开启，外部 Agent 可读取全量数据并通过完整业务命令接管软件数据（排序、启停、安装、故障排查、创建模组/插件文件等）。软件本身不内置模型或 Agent。

## 1. 工作方式

- **手动开启**：GUI 启动时通道默认关闭（不绑定端口、不写端点文件）；只有用户在“人工智能”弹窗中选择并连接外部 Agent 后，`prepare_agent_link()` 才调用 `start_agent_bridge()` 开启通道，环境变量 `MOSSC_AGENT_DISABLED=1` 仍可禁用。
- 通道仅在 `127.0.0.1` 的随机端口监听 TCP（不开放局域网/公网）。
- 端点信息写入 `<数据根>/cache/agent_bridge.json`，包含 `app`（固定为 `MOSSC`）、`protocol`（当前为 2）、`host`、`port`、`token`、`agent_name`、`pid`、`started_at`、`data_root`。
- 请求使用 JSON Lines（UTF-8，单行上限 4 MiB），每行必须携带 `token`（`batch` 内的子请求沿用外层 token）。
- 左下角信息面板的 Agent 栏显示 Agent 名称与“状态：未启用 / 等待连接 / 已连接 / 链路断开”。
- 安全模式下写命令仍受安全模式与运行态门禁限制（只读命令与 `exit_safe_mode` 等仍可执行），通道异常不会让软件崩溃。
- 所有业务命令仍走 `AppService::handle_command`，与界面共享同一份状态、写盘与撤回历史，避免界面与 Agent 各写一份数据。
- **接入状态保持**：`AgentRuntime.linked_agent` 记录成功 `hello` 的 Agent；外部 Agent 握手后关闭 TCP 连接或按需重连时，`agent_link_status` 仍保持 `Connected(名称)`，通道继续监听，直到重新手动连接新 Agent 或关闭软件。
- **控制面性能**：桥接线程完成 JSON 解析；`poll_agent_bridge` 每轮最多处理 64 条消息；`batch` 保留其他事件但只保留最后一个 `StateUpdated`，界面只做一次状态应用/重绘（各业务命令自身写盘逻辑不变）；`snapshot` 按 `(revision, state_version)` 缓存，状态变化或文件写入后自动失效。

## 2. 协议操作（协议 v2）

| op | 说明 |
| --- | --- |
| `hello` | 握手并登记连接；返回应用/协议版本、配置文件、数据根、端点路径、`access: "full"`、`revision` 与能力列表 |
| `ping` | 连通性检查（附 `revision`） |
| `state` | 应用状态摘要：路径、阶段、安全模式、Agent 状态、统计、警告、诊断、N 网状态、模组列表明细（含版本对比）与插件列表；附 `revision` |
| `snapshot` | 全量数据快照：状态、设置（API Key 不输出明文）、配置档案、可执行程序、下载项/下载任务/来源元数据、存档与备份、数据页顶层条目、主题/语言/工具插件 |
| `diagnostics` | 读取警告、诊断、最近状态消息与最近 5 个日志尾部 |
| `command` | 执行完整业务命令，返回消息/错误、精简状态摘要与 `revision` |
| `batch` | 一次执行多条命令（`requests` 数组，元素可带 `id`），统一返回 `revision` 与逐项 `results`；用于高速批量排序/启停 |
| `fs` | 受控数据文件操作：`action` = `list / read / write / mkdir / delete / move / copy / stat`，`root` = `data` 或 `app`，仅允许根目录内相对路径（拒绝绝对路径、`..`、越界链接）；单次读写上限 2 MiB，写入走原子落盘并计入审计消息与 `revision` |

示例批量排序：

```json
{"op":"batch","token":"<token>","requests":[
  {"id":"a","command":"move_mods","ids":[3,4,5],"to":12},
  {"id":"b","command":"set_mods_enabled","ids":[3,4,5],"enabled":true},
  {"id":"c","command":"move_plugins","names":["A.esp","B.esp"],"to":8}
]}
```

### 支持的业务命令

命令名与 `AppCommand` 一一对应，字段为同名 JSON：

- 基础：`refresh`、`undo_history`、`redo_history`、`enter_safe_mode`、`exit_safe_mode`、`export_diagnostics`、`export_mod_list`、`check_nexus_connection`、`set_warning_ignored`。
- 模组/插件：`load_mod_info`、`load_meta`、`toggle_mod`、`set_mod_enabled`、`set_mods_enabled`、`set_all_mods_enabled`、`move_mod`、`move_mods`、`move_mods_to_group`、`toggle_separator`、`create_mod`、`create_separator`、`rename_separator`、`remove_separator`、`set_separator_mods_enabled`、`rename_mod`、`uninstall_mod`、`uninstall_mods`、`backup_mod`、`reinstall_mod`；`toggle_plugin`、`set_plugin_enabled`、`set_plugins_enabled`、`move_plugin`、`move_plugins`、`set_plugin_optional`、`save_meta`。
- 档案/实例：`switch_profile`、`create_profile`、`copy_profile`、`rename_profile`、`delete_profile`、`update_profile_settings`、`load_profile_manager`、`create_instance`、`rename_instance`、`delete_instance`、`switch_instance`、`update_instance_game_path`、`load_instance_manager`、`load_game_ini`、`save_game_ini`、`import_mo2_instance`。
- 安装/封装：`preview_install`、`preview_install_folder`、`preview_install_archive`、`preview_reinstall`、`toggle_install_option`、`confirm_install`、`cancel_install`、`extract_bsa`、`pack_bsa`、`install_plugin_folder`、`install_extension_file`。
- 下载/更新/Overwrite：`handle_nxm_link`、`cancel_download`、`retry_download`、`dismiss_download_task`、`delete_download`、`load_download_info`、`set_download_options`、`check_mod_update`、`check_mods_updates`、`check_all_mod_updates`、`clean_overwrite`、`load_overwrite_entries`、`move_overwrite_data`。
- 存档：`load_save_info`、`backup_saves`、`restore_save_backup`、`delete_save`。
- 排序备份：`backup_mod_order`、`restore_mod_order`、`backup_plugin_order`、`restore_plugin_order`、`load_order_backups`、`restore_mod_order_backup`、`restore_plugin_order_backup`。
- 可执行程序/启动/工具：`load_executable_editor`、`new_executable`、`new_executable_from_data`、`add_executable`、`remove_executable`、`save_executable`、`select_executable`、`run`、`launch_confirmed`、`request_launch_diagnostics`、`run_tool_plugin`。
- 设置/读取：`load_settings`、`save_settings`、`set_theme`、`set_language`、`load_data_preview`。

文件选择器、系统浏览器/资源管理器打开类命令不开放给 Agent；需要创建模组/插件文件时使用 `create_mod`/`create_separator` + `fs write`（例如写入 `mods/<模组名>/...` 或 `root=app` 的 `plugins/<id>/plugin.toml` 与入口脚本）。

## 3. 工作区“人工智能”按钮（手动连接外部 Agent）

左侧工作区“人工智能”（`sb-agent`）打开“选择 Agent”弹窗：

- 首行固定提供 **“通用接入（仅复制提示词）”**（`agent-choice-generic`，`GENERIC_AGENT_CHOICE_ID = "generic"`）：不依赖软件检测、不启动任何程序、不绑定厂商；只准备本地通道、生成标准提示词并复制到剪贴板，用户可粘贴到任意外部 Agent 的新任务/工作模式中。
- 下方列出本机检测到的外部 Agent（桌面应用与 CLI），供一键唤醒。
  - 桌面应用：优先扫描数据根 `agents/`、`apps/` 便携目录，其次读取 Windows 卸载注册表与常见安装目录（后台预热缓存，避免首次点击卡顿）。
  - CLI Agent：扫描 `PATH`、`%APPDATA%\npm`、`%USERPROFILE%\.local\bin`、`.cargo\bin`、`.bun\bin`、`%LOCALAPPDATA%\Programs`、`WindowsApps` 等目录。
- **统一启动方式**：所有桌面 Agent 都按普通方式唤醒程序本身（不拼接厂商私有深链，不依赖未公开的命令行模式）；`ConnectAgent` 成功后把完整标准接入提示词（`<数据根>/cache/agent_connect_prompt.txt` 原文，含当前 port/token/端点/hello 示例）写入系统剪贴板，由用户在 Agent 的工作模式/新会话中粘贴发送；CLI Agent 以简短提示词参数直接启动（`launch=cli`），同时剪贴板保留完整提示词。
- `prepare_agent_link` 统一负责：启动本地通道 → 写入 `cache/agent_connect_prompt.txt` 与 `cache/agent_link.json`（`agent_id`、`agent_name`、`kind`、`launch`、`command`、`prompt_path`、`endpoint_path`、`configured_at`）→ 将 Agent 栏置为“等待连接”。
- 首次接入提示词要求外部 Agent 完成 TCP 握手并等待用户指令，不主动扫描/修改数据；同时告知后续可用的 `state` / `snapshot` / `diagnostics` / `command` / `batch` / `fs` 协议与全量接管模式，再按用户指令操作。
- 提示词跟随管理器当前语言：`zh-*` 中文、`ru` 俄语、其余语言统一英语兜底。

## 4. 相关代码

- `crates/mossc-app/src/agent.rs`：回环 TCP JSON Lines 服务、端点文件、令牌、状态/诊断/插件 JSON 序列化（`AGENT_PROTOCOL_VERSION = 2`）。
- `crates/mossc-app/src/agent_discovery.rs`：外部桌面 Agent 与 CLI 发现、启动、卸载注册表只读缓存与后台预热。
- `crates/mossc-app/src/service/agent_bridge.rs`：`start_agent_bridge`（仅手动连接调用）、`poll_agent_bridge`、`handle_agent_line`、`dispatch_agent_request`、`run_agent_command`、`run_agent_batch`、`agent_snapshot_json`、`agent_prompt_language`、`agent_short_prompt`、`agent_connect_prompt`、`prepare_agent_link`、`cmd_connect_agent`、诊断 JSON。
- `crates/mossc-app/src/service/agent_fs.rs`：受控数据文件 API（根目录限制、路径穿越与符号链接越界防护、原子写入、审计消息）。
- `crates/mossc-app/src/service/helpers/agent.rs`：`agent_command_from_json` 全量业务命令解析（`AppCommand` 字段校验与枚举转换）。
- `crates/mossc-ui/src/render/sidebar.rs`：Agent 信息栏与“人工智能”按钮。
- `crates/mossc-ui/src/render/dialogs/modals/app.rs`：`open_agent_choices_dialog` 外部 Agent 选择弹窗。
- `crates/mossc-ui/src/view/events.rs`（`dispatch` 在 `ConnectAgent` 成功后写入系统剪贴板）、`crates/mossc-ui/src/view/mod.rs`（自适应后台轮询，活跃 120ms / 空闲 600ms，驱动 `poll_background_events` 与 `poll_agent_bridge`；窗口 `Drop` 时 `shutdown()` 停止通道并清理端点文件）。

## 5. 测试覆盖

- `agent.rs`：JSON 转义辅助函数、令牌稳定性。
- `agent_discovery.rs`：外部桌面 Agent 检测、CLI 名单匹配与启动参数模板。
- `service/agent_bridge.rs` 与 `service/tests.rs`：默认关闭与未连接无端点文件、Agent 握手（协议 v2 / full access / batch / fs 能力）、state / snapshot / diagnostics、完整命令映射、批量命令（多命令一次返回 results 与 revision）、受控文件创建/读取/越界拒绝、断线回等待、关闭清理、桌面应用唤醒与接入配置落盘、通用接入、中文/俄语/英语提示词模板与第三方语言英语兜底。
- `ui_smoke.rs`：信息面板 Agent/扫描耗时、版本列颜色状态、外部 Agent 选择弹窗、剪贴板收到完整提示词、接入配置产物。
