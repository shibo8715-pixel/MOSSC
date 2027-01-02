//! 单实例 nxm:// 链接转发：已运行 MOSSC 时，第二次点击 N 网下载按钮启动的新进程
//! 只通过本机回环 TCP 把链接转发给已运行实例，不重复打开窗口。
//!
//! 纯 `std::net` 实现，不依赖额外 crate，也不使用 unsafe。

use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static PENDING: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
static LISTENER_PORT: OnceLock<Option<u16>> = OnceLock::new();

fn pending_queue() -> &'static Mutex<VecDeque<String>> {
    PENDING.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn port_file(root: &Path) -> PathBuf {
    root.join("cache").join("nxm_ipc.port")
}

/// 放入一条待处理链接（来自命令行首次启动或监听线程收到转发）。
pub fn push_pending(url: String) {
    let url = url.trim().trim_matches('"').trim().to_owned();
    if url.is_empty() {
        return;
    }
    let mut q = pending_queue().lock().unwrap_or_else(|e| e.into_inner());
    q.push_back(url);
}

/// 取出所有待处理的 nxm 链接（由界面轮询任务调用）。
pub fn take_pending() -> Vec<String> {
    let mut q = pending_queue().lock().unwrap_or_else(|e| e.into_inner());
    q.drain(..).collect()
}

/// 解析监听线程收到的一行消息；只接受 nxm:// 链接，忽略其他内容。
pub fn parse_ipc_message(line: &str) -> Option<String> {
    let s = line.trim();
    if s.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("nxm://")) {
        Some(s.to_owned())
    } else {
        None
    }
}

/// 启动本机监听（每个进程只启动一次），成功返回端口。
pub fn start_listener(root: &Path) -> Option<u16> {
    *LISTENER_PORT.get_or_init(|| {
        let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        let pf = port_file(root);
        if let Some(parent) = pf.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&pf, port.to_string());
        std::thread::Builder::new()
            .name("mossc-nxm-ipc".into())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    handle_connection(stream);
                }
            })
            .ok()?;
        Some(port)
    })
}

fn handle_connection(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 8192];
    let mut data = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if data.len() >= 8192 || data.contains(&b'\n') {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&data);
    for line in text.lines() {
        if let Some(url) = parse_ipc_message(line) {
            push_pending(url);
            let _ = stream.write_all(b"OK\n");
            return;
        }
    }
    let _ = stream.write_all(b"IGNORED\n");
}

/// 当前进程是否已启动监听（仅主入口 main 会启动，测试窗口不会）。
pub fn is_listener_active() -> bool {
    LISTENER_PORT.get().is_some_and(|p| p.is_some())
}

/// 尝试把 nxm 链接转发给已运行的 MOSSC 实例；返回 true 表示已转发，可退出本进程。
pub fn forward_to_running(url: &str, root: &Path) -> bool {
    let Ok(port_text) = fs::read_to_string(port_file(root)) else {
        return false;
    };
    let Ok(port) = port_text.trim().parse::<u16>() else {
        return false;
    };
    if port == 0 {
        return false;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let line = format!("{}\n", url.trim());
    if stream.write_all(line.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }
    let mut reply = [0u8; 32];
    matches!(stream.read(&mut reply), Ok(n) if n > 0 && reply[..n].starts_with(b"OK"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_message_accepts_only_nxm_links() {
        assert_eq!(
            parse_ipc_message("nxm://skyrimspecialedition/mods/1/files/2?key=k\r\n").as_deref(),
            Some("nxm://skyrimspecialedition/mods/1/files/2?key=k")
        );
        assert!(parse_ipc_message("https://evil.example").is_none());
        assert!(parse_ipc_message("").is_none());
        // 非 ASCII 输入不能因按字节切片而 panic。
        assert!(parse_ipc_message("中文中文中文😀a中").is_none());
    }

    #[test]
    fn listener_forwards_link_to_pending_queue() {
        let root = std::env::temp_dir().join(format!("mossc-nxm-ipc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let _ = take_pending();
        let port = start_listener(&root).expect("本机回环监听应成功");
        assert!(port > 0);
        assert!(is_listener_active());
        let url = "nxm://skyrimspecialedition/mods/1/files/2?key=k";
        assert!(forward_to_running(url, &root));
        let mut got = Vec::new();
        for _ in 0..50 {
            got.extend(take_pending());
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(got, vec![url.to_string()]);
        let _ = fs::remove_dir_all(&root);
    }
}