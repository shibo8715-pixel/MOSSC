//! agent 相关服务层测试。

use super::*;

#[test]
fn nxm_link_command_validates_and_asks_for_api_key_without_starting_network() {
    let f = Fixture::new();
    let mut svc = f.open();

    // 非 nxm 文本直接报错，不启动任何后台任务。
    let ev = svc.handle_command(AppCommand::HandleNxmLink("https://example.com".into()));
    let err = error_text_opt(&ev).expect("非法链接应报错");
    assert!(err.contains("无法处理 N 网下载链接"), "{err}");
    assert!(svc.state().download_tasks.is_empty());
    assert_eq!(svc.state().downloads_active, 0);

    // 合法链接但未配置 API Key：提示错误并要求打开设置 Nexus 页，不访问网络。
    let ev = svc.handle_command(AppCommand::HandleNxmLink(
        "nxm://skyrimspecialedition/mods/12345/files/67890?key=abc&expires=1799999999&user_id=1".into(),
    ));
    let err = error_text_opt(&ev).expect("缺少 API Key 应提示");
    assert!(err.contains("尚未配置 N 网 API Key"), "{err}");
    assert!(ev.iter().any(|e| matches!(e, AppEvent::OpenNexusSettings)));
    assert!(svc.state().download_tasks.is_empty());
    assert_eq!(svc.state().downloads_active, 0);

    // 取消/关闭不存在的任务不应 panic。
    let ev = svc.handle_command(AppCommand::CancelDownload(99));
    assert!(ev.iter().any(|e| matches!(e, AppEvent::Status(_))));
    let ev = svc.handle_command(AppCommand::DismissDownloadTask(99));
    assert!(ev.iter().any(|e| matches!(e, AppEvent::Status(_))));
}

#[test]
fn agent_bridge_handshake_state_command_and_disconnect_work() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    use std::time::Duration;

    fn bridge_call(svc: &mut AppService, stream: &mut TcpStream, line: &str) -> String {
        stream.write_all(line.as_bytes()).unwrap();
        stream.write_all(b"\n").unwrap();
        stream.flush().unwrap();
        let mut buf = Vec::new();
        let mut b = [0u8; 256];
        for _ in 0..1000 {
            svc.poll_agent_bridge();
            let mut saw_byte = false;
            loop {
                match stream.read(&mut b) {
                    Ok(0) => break,
                    Ok(n) => {
                        saw_byte = true;
                        buf.extend_from_slice(&b[..n]);
                        if buf.contains(&b'\n') {
                            break;
                        }
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut =>
                    {
                        break;
                    }
                    Err(e) => panic!("读取 Agent 响应失败：{e}"),
                }
            }
            if buf.contains(&b'\n') {
                break;
            }
            if !saw_byte {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        String::from_utf8_lossy(&buf).trim().to_owned()
    }

    let f = Fixture::new();
    let mut svc = f.open();
    // 手动连接前通道保持关闭，不监听端口、不写端点文件。
    assert_eq!(svc.state().agent_link_status, AgentLinkStatus::Disabled);
    assert!(!f.root.join(crate::agent::AGENT_ENDPOINT_REL_PATH).exists());
    // 选择列表只包含本机发现的外部 Agent（不再有内置占位项）。
    let choices = svc.handle_command(AppCommand::LoadAgentChoices);
    assert!(choices.iter().any(|e| matches!(e, AppEvent::AgentChoices(_))));
    assert!(svc.start_agent_bridge());
    assert_eq!(svc.state().agent_link_status, AgentLinkStatus::Waiting);
    let port = svc.agent_bridge_port().unwrap();
    let endpoint_path = f.root.join(crate::agent::AGENT_ENDPOINT_REL_PATH);
    let endpoint = crate::download::parse_json(&read_text(&endpoint_path)).unwrap();
    let token = endpoint.get("token").and_then(|v| v.as_str()).unwrap().to_owned();
    assert_eq!(endpoint.get("port").and_then(|v| v.as_f64()), Some(port as f64));

    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_nonblocking(true).unwrap();
    // 错误令牌被拒绝。
    let bad = bridge_call(
        &mut svc,
        &mut stream,
        r#"{"op":"state","token":"wrong"}"#,
    );
    assert!(bad.contains("\"ok\":false"), "{bad}");
    // hello 握手。
    let hello = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"hello","token":"{token}","agent_name":"测试 Agent"}}"#),
    );
    assert!(hello.contains("\"ok\":true") && hello.contains("\"protocol\":2"), "{hello}");
    assert!(hello.contains("\"access\":\"full\"") && hello.contains("\"batch\""), "{hello}");
    assert_eq!(
        svc.state().agent_link_status,
        AgentLinkStatus::Connected("测试 Agent".into())
    );
    assert_eq!(svc.state().agent_name, "测试 Agent");
    // state / diagnostics。
    let state_resp = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"state","token":"{token}"}}"#),
    );
    let parsed = crate::download::parse_json(&state_resp)
        .unwrap_or_else(|e| panic!("state JSON 解析失败：{e}\n{state_resp}"));
    assert!(parsed.get("mods").and_then(|v| v.as_array()).is_some(), "{state_resp}");
    assert_eq!(parsed.get("profile").and_then(|v| v.as_str()), Some("UK"));
    let diag = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"diagnostics","token":"{token}"}}"#),
    );
    assert!(diag.contains("\"ok\":true") && diag.contains("\"logs\""), "{diag}");
    // 受控命令：刷新 + 切换模组。
    let refresh = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"command","token":"{token}","command":"refresh"}}"#),
    );
    assert!(refresh.contains("\"ok\":true"), "{refresh}");
    let id = mod_id(svc.state(), "DisabledMod");
    let toggle = bridge_call(
        &mut svc,
        &mut stream,
        &format!(
            r#"{{"op":"command","token":"{token}","command":"toggle_mod","id":{id}}}"#
        ),
    );
    assert!(toggle.contains("\"ok\":true"), "{toggle}");
    assert!(svc.state().mods.iter().find(|m| m.name == "DisabledMod").unwrap().active);

    // 批量协议：一次请求执行多条业务命令并返回逐项结果与版本号。
    let high_id = mod_id(svc.state(), "HighMod");
    let batch = bridge_call(
        &mut svc,
        &mut stream,
        &format!(
            r#"{{"op":"batch","token":"{token}","requests":[{{"id":1,"command":"set_mod_enabled","id":{high_id},"enabled":false}},{{"id":2,"command":"save_meta","id":{id},"version":"9.9","notes":"agent"}}]}}"#
        ),
    );
    assert!(batch.contains("\"ok\":true") && batch.contains("\"results\""), "{batch}");
    assert!(batch.contains("\"revision\""), "{batch}");
    assert!(!svc.state().mods.iter().find(|m| m.name == "HighMod").unwrap().active);
    assert_eq!(
        svc.state().mods.iter().find(|m| m.name == "DisabledMod").unwrap().version.as_deref(),
        Some("9.9")
    );
    // 全量快照：包含设置/可执行程序/下载/存档/扩展等数据，且不暴露 API Key 明文。
    let snapshot = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"snapshot","token":"{token}"}}"# ),
    );
    let snap = crate::download::parse_json(&snapshot)
        .unwrap_or_else(|e| panic!("snapshot JSON 解析失败：{e}\n{snapshot}"));
    for key in ["state", "settings", "executables", "downloads", "download_tasks", "saves", "themes", "languages", "tool_plugins"] {
        assert!(snap.get(key).is_some(), "snapshot 缺少 {key}: {snapshot}");
    }
    assert!(!snapshot.contains("\"nexus_api_key\""), "快照不得输出 API Key 明文：{snapshot}");
    // 受控文件 API：在数据根内创建模组文件、读取并拒绝越界路径。
    let mkdir = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"fs","token":"{token}","action":"mkdir","root":"data","path":"mods/AgentMade"}}"#),
    );
    assert!(mkdir.contains("\"ok\":true"), "{mkdir}");
    let write = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"fs","token":"{token}","action":"write","root":"data","path":"mods/AgentMade/plugin.txt","content":"hello-agent"}}"#),
    );
    assert!(write.contains("\"ok\":true"), "{write}");
    let read = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"fs","token":"{token}","action":"read","root":"data","path":"mods/AgentMade/plugin.txt"}}"#),
    );
    assert!(read.contains("hello-agent"), "{read}");
    let escape = bridge_call(
        &mut svc,
        &mut stream,
        &format!(r#"{{"op":"fs","token":"{token}","action":"write","root":"data","path":"../escape.txt","content":"x"}}"#),
    );
    assert!(escape.contains("\"ok\":false"), "{escape}");

    // 外部 Agent 握手后断开/按需重连是常见用法：连接表清空，但已接入状态与 Agent 名称保留，
    // 通道继续监听，不再退回 Waiting。
    drop(stream);
    for _ in 0..100 {
        svc.poll_agent_bridge();
        if svc.agent.clients.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(svc.agent.clients.is_empty());
    assert_eq!(
        svc.state().agent_link_status,
        AgentLinkStatus::Connected("测试 Agent".into())
    );
    assert_eq!(svc.state().agent_name, "测试 Agent");
    svc.shutdown();
    assert!(!endpoint_path.exists(), "关闭服务时清理 Agent 端点文件");
}

#[test]
fn connect_external_doubao_agent_writes_prompt_and_link_config() {
    let f = Fixture::new();
    let fake_exe = f.root.join("agents/Doubao/app/Doubao.exe");
    fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
    // 仅放一个占位文件用于“发现”断言；本测试不实际启动任何外部程序，避免误触系统安全防护。
    fs::write(&fake_exe, b"fake").unwrap();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::LoadAgentChoices);
    assert!(events.iter().any(|e| matches!(
        e,
        AppEvent::AgentChoices(list) if list.iter().any(|a| a.id == "app-doubao" && a.kind == AgentKind::Application)
    )));
    // 直接验证接入配置与提示词生成（不拉起外部应用）。
    svc.prepare_agent_link(
        "app-doubao",
        "豆包",
        "application",
        "application",
        &fake_exe.to_string_lossy(),
    )
    .expect("写入接入提示词与链接配置");
    let prompt = read_text(&f.root.join("cache/agent_connect_prompt.txt"));
    assert!(prompt.contains("agent_bridge.json"), "{prompt}");
    assert!(prompt.contains("127.0.0.1:"), "{prompt}");
    assert!(prompt.contains("\"op\":\"hello\""), "{prompt}");
    let token = svc.agent.bridge.as_ref().map(|b| b.token().to_owned()).unwrap_or_default();
    let port = svc.agent_bridge_port().unwrap_or(0);
    assert!(!token.is_empty() && prompt.contains(&token), "{prompt}");
    assert!(prompt.contains(&format!("127.0.0.1:{port}")), "{prompt}");
    // 首次接入完成握手并等待指令；用户手动连接后通道处于全量接管模式。
    assert!(prompt.contains("全量接管模式"), "{prompt}");
    assert!(prompt.contains("snapshot") && prompt.contains("\"op\":\"batch\"") && prompt.contains("fs"), "{prompt}");
    assert!(prompt.contains("收到 hello ok 后只需等待用户指令"), "{prompt}");
    assert!(!prompt.contains("立即接管") && !prompt.contains("请不要调用"), "{prompt}");
    let cfg = read_text(&f.root.join("cache/agent_link.json"));
    assert!(cfg.contains("app-doubao") && cfg.contains("agent_connect_prompt.txt"));
    assert!(
        cfg.contains("\"kind\":\"application\"")
            && cfg.contains("\"launch\":\"application\""),
        "{cfg}"
    );
    // 初始提示词 / 短提示词跟随管理器当前语言（中文、俄语、英语兜底）。
    let prompt_path = f.root.join("cache/agent_connect_prompt.txt");
    svc.state_mut().language = "ru".into();
    let ru = svc.agent_connect_prompt("豆包");
    assert!(ru.contains("Пользователь вручную открыл") && ru.contains(&token), "{ru}");
    assert!(!ru.contains("你是接入 MOSSC"), "{ru}");
    let ru_short = svc.agent_short_prompt(&prompt_path);
    assert!(ru_short.starts_with("Прочитай") && !ru_short.contains("接管"), "{ru_short}");
    svc.state_mut().language = "en-US".into();
    let en = svc.agent_connect_prompt("Doubao");
    assert!(en.contains("The user has manually connected") && en.contains(&token), "{en}");
    assert!(!en.contains("你是接入 MOSSC"), "{en}");
    let en_short = svc.agent_short_prompt(&prompt_path);
    assert!(en_short.starts_with("Read ") && en_short.contains("handshake"), "{en_short}");
    // 三种语言之外的外部语言包也回退英语。
    svc.state_mut().language = "ja-custom".into();
    assert!(svc.agent_connect_prompt("Agent").contains("The user has manually connected"));
    svc.state_mut().language = "zh-CN".into();
    assert!(svc.agent_connect_prompt("豆包").contains("你是接入 MOSSC 模组管理器"));
    assert_eq!(svc.state().agent_name, "豆包");
    assert_eq!(svc.state().agent_link_status, AgentLinkStatus::Waiting);
    assert!(svc.agent_bridge_port().is_some());
    svc.shutdown();
}

#[test]
fn generic_agent_connect_writes_prompt_without_launching_specific_app() {
    let f = Fixture::new();
    let mut svc = f.open();
    let events = svc.handle_command(AppCommand::ConnectAgent {
        id: GENERIC_AGENT_CHOICE_ID.into(),
    });
    assert!(events.iter().any(|e| matches!(e, AppEvent::Status(msg) if msg.contains("通用接入提示词"))), "{events:?}");
    let prompt = read_text(&f.root.join("cache/agent_connect_prompt.txt"));
    assert!(prompt.contains("\"op\":\"hello\"") && prompt.contains("127.0.0.1:"));
    let token = svc.agent.bridge.as_ref().map(|b| b.token().to_owned()).unwrap_or_default();
    assert!(!token.is_empty() && prompt.contains(&token));
    let cfg = read_text(&f.root.join("cache/agent_link.json"));
    assert!(
        cfg.contains("\"agent_id\":\"generic\"")
            && cfg.contains("\"kind\":\"generic\"")
            && cfg.contains("\"launch\":\"clipboard\""),
        "{cfg}"
    );
    assert_eq!(svc.state().agent_name, DEFAULT_AGENT_NAME);
    assert_eq!(svc.state().agent_link_status, AgentLinkStatus::Waiting);
    assert!(svc.agent_bridge_port().is_some());
    svc.shutdown();
}

#[test]
fn agent_batch_coalesces_state_events_and_snapshot_cache_invalidates() {
    let f = Fixture::new();
    let mut svc = f.open();
    assert!(svc.start_agent_bridge());
    let token = svc.agent.bridge.as_ref().map(|b| b.token().to_owned()).unwrap();
    let high_id = mod_id(svc.state(), "HighMod");
    let batch_req = crate::download::parse_json(&format!(
        r#"{{"op":"batch","token":"{token}","requests":[{{"id":1,"command":"set_mod_enabled","id":{high_id},"enabled":false}},{{"id":2,"command":"set_mod_enabled","id":{high_id},"enabled":true}}]}}"#
    ))
    .unwrap();
    let (resp, events) = svc.handle_agent_parsed_line(1, Ok(batch_req), &token);
    assert!(resp.contains("\"ok\":true") && resp.contains("\"results\""), "{resp}");
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, AppEvent::StateUpdated(_)))
            .count(),
        1,
        "batch 应只保留最终 StateUpdated 事件"
    );
    let snapshot_req = crate::download::parse_json(&format!(
        r#"{{"op":"snapshot","token":"{token}"}}"#
    ))
    .unwrap();
    let (first, _) = svc.handle_agent_parsed_line(1, Ok(snapshot_req), &token);
    assert!(svc.agent.snapshot_cache.is_some());
    // 相同 revision/state_version 命中缓存；窗口状态变更后缓存失效。
    svc.handle_command(AppCommand::SetTheme("dark".into()));
    assert!(svc.agent.snapshot_cache.is_none());
    let snapshot_req2 = crate::download::parse_json(&format!(
        r#"{{"op":"snapshot","token":"{token}"}}"#
    ))
    .unwrap();
    let (second, _) = svc.handle_agent_parsed_line(1, Ok(snapshot_req2), &token);
    assert!(second.contains("\"ok\":true"));
    assert_ne!(first, second, "状态变化后 snapshot 应重新生成");
    svc.shutdown();
}

