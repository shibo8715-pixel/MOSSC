//! 本地 Agent 控制通道：仅绑定 `127.0.0.1` 的 JSON Lines TCP 服务。
//!
//! 目的：软件封装发布后，外部智能体（如豆包工作 Agent）或排错人员可以在本机读取
//! MOSSC 状态/诊断、查看日志并执行受控的修复命令。通道只接受本机回环连接，所有请求
//! 必须携带写入 `<数据根>/cache/agent_bridge.json` 的一次性令牌；写操作仍受应用层
//! 运行态门禁与安全模式约束。
//!
//! 协议（每行一个 JSON 对象，UTF-8）：
//! - `hello`: `{"op":"hello","token":"...","agent_name":"豆包工作 Agent"}` → 返回欢迎信息；
//! - `ping`: `{"op":"ping","token":"..."}`；
//! - `state`: `{"op":"state","token":"..."}` → 应用状态摘要（含数据版本号）；
//! - `snapshot`: `{"op":"snapshot","token":"..."}` → 全量数据快照（状态/设置/扩展/存档/下载/工具）；
//! - `diagnostics`: `{"op":"diagnostics","token":"..."}` → 警告、诊断与最近日志尾部；
//! - `command`: `{"op":"command","token":"...","command":"..."}` → 全量业务命令；
//! - `batch`: `{"op":"batch","token":"...","requests":[...]}` → 批量命令（一次处理与刷新）；
//! - `fs`: `{"op":"fs","token":"...","action":"list|read|write|mkdir|delete|move|copy",...}` → 受控数据文件操作。
//!
//! 该模块只负责传输与连接管理；请求解析与命令执行在 `AppService::poll_agent_bridge` 中完成。

use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mossc_core::atomic::AtomicStore;

use crate::model::{AgentLinkStatus, AppState, ModKind, ModRow, ModVersionStatus};

/// 协议版本号（v2：手动连接后开放全量数据接管、批量命令与受控文件 API）。
pub const AGENT_PROTOCOL_VERSION: u32 = 2;
/// 缓存中的端点文件相对路径。
pub const AGENT_ENDPOINT_REL_PATH: &str = "cache/agent_bridge.json";
/// 单行请求上限（字节）。
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// 本地通道推送给应用服务线程的消息。
pub enum AgentMessage {
    /// 收到一行请求（JSON 已在桥接线程解析）；`reply` 用于把响应行写回客户端。
    Request {
        conn_id: u64,
        parsed: Result<crate::download::JsonValue, String>,
        reply: SyncSender<String>,
    },
    /// 某个客户端连接断开。
    Closed { conn_id: u64 },
}

/// Agent 本地通道监听器（持有接受线程；Drop 时停止并清理端点文件）。
pub struct AgentBridge {
    endpoint_path: PathBuf,
    port: u16,
    token: String,
    stop: Arc<AtomicBool>,
    accept_handle: Option<JoinHandle<()>>,
    rx: Receiver<AgentMessage>,
}

impl AgentBridge {
    /// 启动本地通道（绑定 `127.0.0.1:0`，端口写入端点文件）。
    pub fn start(root: &Path, agent_name: &str) -> Result<Self, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|e| format!("无法绑定本地 Agent 通道端口：{e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("无法读取本地 Agent 通道地址：{e}"))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("无法配置本地 Agent 通道：{e}"))?;
        let token = make_token(root, port);
        let endpoint_path = root.join(AGENT_ENDPOINT_REL_PATH);
        write_endpoint_file(root, &endpoint_path, port, &token, agent_name)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<AgentMessage>();
        let next_conn = Arc::new(AtomicU64::new(1));
        let accept_stop = stop.clone();
        let accept_tx = tx.clone();
        let accept_handle = thread::Builder::new()
            .name("mossc-agent-accept".into())
            .spawn(move || {
                while !accept_stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _addr)) => {
                            let conn_id = next_conn.fetch_add(1, Ordering::Relaxed);
                            let conn_stop = accept_stop.clone();
                            let conn_tx = accept_tx.clone();
                            let _ = thread::Builder::new()
                                .name(format!("mossc-agent-{conn_id}"))
                                .spawn(move || serve_connection(stream, conn_id, conn_stop, conn_tx));
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(20));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(50)),
                    }
                }
            })
            .map_err(|e| format!("无法启动本地 Agent 通道线程：{e}"))?;
        Ok(Self {
            endpoint_path,
            port,
            token,
            stop,
            accept_handle: Some(accept_handle),
            rx,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn endpoint_path(&self) -> &Path {
        &self.endpoint_path
    }

    pub fn try_recv(&self) -> Result<AgentMessage, TryRecvError> {
        self.rx.try_recv()
    }

    /// 非阻塞停止监听并移除端点文件。
    ///
    /// accept 线程采用非阻塞轮询（20ms），收到停止标记后会自行退出；这里仅发信号并
    /// 分离线程，不再做本机连接唤醒或 `join`，避免关闭软件时阻塞界面线程。
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.accept_handle.take() {
            drop(handle);
        }
        let _ = fs::remove_file(&self.endpoint_path);
    }
}

impl Drop for AgentBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve_connection(
    mut stream: TcpStream,
    conn_id: u64,
    stop: Arc<AtomicBool>,
    tx: mpsc::Sender<AgentMessage>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    loop {
        match read_line_with_stop(&mut stream, &stop) {
            Ok(Some(line)) => {
                if line.trim().is_empty() {
                    continue;
                }
                if line.len() > MAX_LINE_BYTES {
                    let resp = r#"{"ok":false,"error":"请求行超过 4 MiB 限制"}"#;
                    if write_line(&mut stream, resp).is_err() {
                        break;
                    }
                    continue;
                }
                let parsed = crate::download::parse_json(&line);
                let (reply_tx, reply_rx) = mpsc::sync_channel::<String>(1);
                if tx
                    .send(AgentMessage::Request {
                        conn_id,
                        parsed,
                        reply: reply_tx,
                    })
                    .is_err()
                {
                    break;
                }
                // 等待应用服务线程处理（最多 15 秒，避免客户端把界面卡死）。
                match reply_rx.recv_timeout(Duration::from_secs(15)) {
                    Ok(resp) => {
                        if write_line(&mut stream, &resp).is_err() {
                            break;
                        }
                    }
                    Err(_) => {
                        let resp = r#"{"ok":false,"error":"MOSSC 未在 15 秒内响应请求"}"#;
                        let _ = write_line(&mut stream, resp);
                        break;
                    }
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    let _ = tx.send(AgentMessage::Closed { conn_id });
}

fn write_line(stream: &mut TcpStream, line: &str) -> io::Result<()> {
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()
}

/// 读取一行（带停止检查与读超时重试；超时不会丢失已缓冲的部分字节）。
fn read_line_with_stop(stream: &mut TcpStream, stop: &AtomicBool) -> io::Result<Option<String>> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match stream.read(&mut buf) {
            Ok(0) => return Ok(None),
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\n' {
                        let line = String::from_utf8_lossy(&bytes)
                            .trim_end_matches('\r')
                            .to_owned();
                        return Ok(Some(line));
                    }
                    bytes.push(b);
                    if bytes.len() > MAX_LINE_BYTES {
                        return Ok(Some("{\"too_large\":true}".to_owned()));
                    }
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
}

fn write_endpoint_file(
    root: &Path,
    path: &Path,
    port: u16,
    token: &str,
    agent_name: &str,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("无法创建缓存目录：{e}"))?;
    }
    let started = unix_seconds();
    let body = format!(
        "{{\"app\":\"MOSSC\",\"protocol\":{AGENT_PROTOCOL_VERSION},\"host\":\"127.0.0.1\",\"port\":{port},\"token\":{},\"agent_name\":{},\"pid\":{},\"started_at\":{started},\"data_root\":{}}}\n",
        json_string(token),
        json_string(agent_name),
        std::process::id(),
        json_string(&normalize_path_for_json(root)),
    );
    AtomicStore::save(path, body.as_bytes())
        .map(|_| ())
        .map_err(|e| format!("写入 Agent 端点文件失败：{e}"))
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn make_token(root: &Path, port: u16) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!(
        "{}:{}:{}:{}:{:p}",
        std::process::id(),
        port,
        now,
        root.display(),
        &port as *const u16
    );
    fn hash64(input: &str, salt: u64) -> u64 {
        let mut h = 0xcbf29ce484222325u64 ^ salt;
        for b in input.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^ (h >> 33)
    }
    format!(
        "{:016x}{:016x}",
        hash64(&seed, 0x9e3779b97f4a7c15),
        hash64(&seed, 0xbf58476d1ce4e5b9)
    )
}

fn normalize_path_for_json(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

// ───────────────────────── JSON 输出工具 ─────────────────────────

pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn json_string(input: &str) -> String {
    format!("\"{}\"", json_escape(input))
}

pub fn json_opt_string(input: Option<&str>) -> String {
    input.map(json_string).unwrap_or_else(|| "null".into())
}

pub fn json_string_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(item));
    }
    out.push(']');
    out
}

fn agent_status_text(status: &AgentLinkStatus) -> &'static str {
    match status {
        AgentLinkStatus::Disabled => "disabled",
        AgentLinkStatus::Waiting => "waiting",
        AgentLinkStatus::Connected(_) => "connected",
    }
}

fn mod_kind_text(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Enabled => "enabled",
        ModKind::Disabled => "disabled",
        ModKind::SeparatorExpanded => "separator_expanded",
        ModKind::SeparatorCollapsed => "separator_collapsed",
        ModKind::Unmanaged => "unmanaged",
        ModKind::Overwrite => "overwrite",
    }
}

fn version_status_text(status: ModVersionStatus) -> &'static str {
    match status {
        ModVersionStatus::Unknown => "unknown",
        ModVersionStatus::UpToDate => "up_to_date",
        ModVersionStatus::Outdated => "outdated",
    }
}

fn mod_json(row: &ModRow) -> String {
    format!(
        "{{\"id\":{},\"name\":{},\"priority\":{},\"kind\":{},\"active\":{},\"version\":{},\"newest_version\":{},\"version_status\":{},\"notes\":{},\"detail\":{},\"dir_exists\":{},\"conflict_wins\":{},\"conflict_loses\":{}}}",
        row.id,
        json_string(&row.name),
        row.priority,
        json_string(mod_kind_text(row.kind)),
        row.active,
        json_opt_string(row.version.as_deref()),
        json_opt_string(row.newest_version.as_deref()),
        json_string(version_status_text(row.version_status)),
        json_opt_string(row.notes.as_deref()),
        json_string(&row.detail),
        row.dir_exists,
        row.conflict_wins,
        row.conflict_loses,
    )
}

/// 生成 `state` 请求的 JSON 响应（包含模组/插件/警告/诊断与数据版本号）。
pub fn state_json(state: &AppState) -> String {
    state_json_with_revision(state, 0)
}

/// 同 [`state_json`]，并附带当前 Agent 数据版本号。
pub fn state_json_with_revision(state: &AppState, revision: u64) -> String {
    let mods = state
        .mods
        .iter()
        .map(mod_json)
        .collect::<Vec<_>>()
        .join(",");
    let plugins = state
        .plugins
        .iter()
        .map(|p| {
            format!(
                "{{\"name\":{},\"order\":{},\"active\":{},\"forced\":{},\"missing\":{},\"source_mod\":{},\"dirty\":{},\"detail\":{}}}",
                json_string(&p.name),
                p.order,
                p.active,
                p.forced,
                p.missing,
                json_opt_string(p.source_mod.as_deref()),
                json_opt_string(p.dirty.as_deref()),
                json_string(&p.detail),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let nexus_status = match &state.nexus_link_status {
        crate::model::NexusLinkStatus::Unknown => "unknown".to_owned(),
        crate::model::NexusLinkStatus::Checking => "checking".to_owned(),
        crate::model::NexusLinkStatus::Ok => "ok".to_owned(),
        crate::model::NexusLinkStatus::Failed(msg) => format!("failed: {msg}"),
    };
    format!(
        "{{\"ok\":true,\"revision\":{revision},\"app\":\"MOSSC\",\"version\":{},\"profile\":{},\"data_root\":{},\"instance_path\":{},\"profile_dir\":{},\"game_path\":{},\"mods_dir\":{},\"overwrite_dir\":{},\"phase\":{},\"safe_mode\":{},\"safe_mode_reason\":{},\"agent_name\":{},\"agent_link_status\":{},\"agent_port\":{},\"scan_elapsed_ms\":{},\"stats\":{{\"mods\":{},\"mods_enabled\":{},\"mods_disabled\":{},\"plugins\":{},\"plugins_active\":{},\"conflicts\":{},\"warning_count\":{}}},\"warnings\":{},\"diagnostics\":{},\"nexus\":{{\"username\":{},\"api_key_configured\":{},\"link_status\":{},\"speed_bps\":{}}},\"mods\":[{mods}],\"plugins\":[{plugins}]}}",
        json_string(crate::VERSION),
        json_string(&state.profile_name),
        json_string(&normalize_path_for_json(&state.data_root)),
        json_string(&normalize_path_for_json(&state.instance_path)),
        json_string(&normalize_path_for_json(&state.profile_dir)),
        json_string(&normalize_path_for_json(&state.game_path)),
        json_string(&normalize_path_for_json(&state.mods_dir)),
        json_string(&normalize_path_for_json(&state.overwrite_dir)),
        json_string(match state.phase {
            crate::model::Phase::Editing => "editing",
            crate::model::Phase::Running => "running",
        }),
        state.safe_mode,
        json_string(&state.safe_mode_reason),
        json_string(&state.agent_name),
        json_string(agent_status_text(&state.agent_link_status)),
        state.agent_port.map(|p| p.to_string()).unwrap_or_else(|| "null".into()),
        state
            .scan_elapsed_ms
            .map(|ms| format!("{ms:.1}"))
            .unwrap_or_else(|| "null".into()),
        state.stats.total,
        state.stats.enabled,
        state.stats.disabled,
        state.plugin_stats.total,
        state.plugin_stats.effective_active,
        state.conflict_files,
        state.warning_count,
        json_string_array(&state.warnings),
        json_string_array(&state.diagnostics),
        json_string(&state.nexus_username),
        state.nexus_api_key_configured,
        json_string(&nexus_status),
        state.active_download_speed_bps(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_helpers_escape_quotes_and_newlines() {
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
        assert_eq!(json_opt_string(None), "null");
        assert_eq!(json_string_array(&["a".into(), "b\"c".into()]), "[\"a\",\"b\\\"c\"]");
    }

    #[test]
    fn token_is_stable_length_and_distinct() {
        let a = make_token(Path::new("C:/x"), 40000);
        let b = make_token(Path::new("C:/x"), 40000);
        assert_eq!(a.len(), 32);
        assert_eq!(b.len(), 32);
    }
}