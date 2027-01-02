//! USVFS 会话日志排空、环形缓冲与钩子诊断。
//!
//! - 后台每 15ms 排空一次 USVFS 日志共享内存队列（由 `worker` 的循环驱动）；
//! - 环形缓冲：最近 1024 行、钩子诊断 512 条；
//! - 追加写入会话日志文件，单会话上限 8 MiB；超限后只停止写盘，继续排空与保留环形缓冲；
//! - 识别 `existing hook to <hex> in <module>` 行，标记已知可疑地址 `0x5541544157535540`。

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

pub const RECENT_LINE_CAP: usize = 1024;
pub const HOOK_CAP: usize = 512;
pub const LOG_FILE_CAP: u64 = 8 * 1024 * 1024;
pub const SUSPICIOUS_HOOK_ADDRESS: u64 = 0x5541_5441_5753_5540;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookDiagnostic {
    pub address: u64,
    pub raw_address: String,
    pub module: String,
    pub suspicious: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSnapshot {
    pub total_lines: u64,
    pub log_bytes: u64,
    pub log_write_stopped: bool,
    pub hooks: Vec<HookDiagnostic>,
    pub suspect_count: usize,
    pub recent_lines: Vec<String>,
}

/// 从一行 USVFS 日志中解析 `existing hook to <hex> in <module>`。
pub fn parse_hook_line(line: &str) -> Option<HookDiagnostic> {
    let (_, rest) = line.split_once("existing hook to ")?;
    let (addr_tok, after) = rest.split_once(" in ")?;
    let raw = addr_tok.trim();
    let hex = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw)
        .trim();
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let address = u64::from_str_radix(hex, 16).ok()?;
    let module = after.trim().trim_end_matches(['\r', '\n']).to_string();
    if module.is_empty() {
        return None;
    }
    Some(HookDiagnostic {
        address,
        raw_address: hex.to_ascii_lowercase(),
        suspicious: address == SUSPICIOUS_HOOK_ADDRESS,
        module,
    })
}

pub struct SessionLog {
    recent: VecDeque<String>,
    hooks: VecDeque<HookDiagnostic>,
    total_lines: u64,
    log_bytes: u64,
    log_write_stopped: bool,
    pending: String,
    file: Option<File>,
    recent_cap: usize,
    hook_cap: usize,
    file_cap: u64,
}

impl SessionLog {
    pub fn new(log_path: Option<&Path>) -> io::Result<Self> {
        Self::with_limits(log_path, RECENT_LINE_CAP, HOOK_CAP, LOG_FILE_CAP)
    }

    pub fn with_limits(
        log_path: Option<&Path>,
        recent_cap: usize,
        hook_cap: usize,
        file_cap: u64,
    ) -> io::Result<Self> {
        let file = match log_path {
            Some(p) => {
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                Some(
                    OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .open(p)?,
                )
            }
            None => None,
        };
        Ok(Self {
            recent: VecDeque::new(),
            hooks: VecDeque::new(),
            total_lines: 0,
            log_bytes: 0,
            log_write_stopped: false,
            pending: String::new(),
            file,
            recent_cap: recent_cap.max(1),
            hook_cap: hook_cap.max(1),
            file_cap,
        })
    }

    /// 接收一段可能不完整的日志文本，按行切分后归档。
    pub fn push_chunk(&mut self, chunk: &str) {
        self.pending.push_str(chunk);
        loop {
            let Some(pos) = self.pending.find('\n') else { break };
            let line: String = self.pending.drain(..=pos).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            self.accept_line(line);
        }
    }

    /// 排空结束时调用：把末尾没有换行的残余也当作一行。
    pub fn finish_pending(&mut self) {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.accept_line(line.trim_end_matches(['\n', '\r']));
        }
    }

    fn accept_line(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        self.total_lines += 1;
        if self.recent.len() >= self.recent_cap {
            self.recent.pop_front();
        }
        self.recent.push_back(line.to_string());
        if let Some(hook) = parse_hook_line(line) {
            if self.hooks.len() >= self.hook_cap {
                self.hooks.pop_front();
            }
            self.hooks.push_back(hook);
        }
        if let Some(file) = self.file.as_mut() {
            if !self.log_write_stopped {
                let mut bytes = Vec::with_capacity(line.len() + 1);
                bytes.extend_from_slice(line.as_bytes());
                bytes.push(b'\n');
                if self.log_bytes + bytes.len() as u64 <= self.file_cap {
                    if file.write_all(&bytes).is_ok() {
                        self.log_bytes += bytes.len() as u64;
                    } else {
                        self.log_write_stopped = true;
                    }
                } else {
                    self.log_write_stopped = true;
                }
            }
        }
    }

    /// 反复调用 `fetch(buf) -> Some(len)` 从 USVFS 队列取消息，一直取到空或达到本轮上限。
    ///
    /// `fetch` 返回 `None` 表示队列为空或调用失败。返回本轮消费的字节数。
    pub fn drain_with<F>(&mut self, mut fetch: F) -> usize
    where
        F: FnMut(&mut [u8]) -> Option<usize>,
    {
        let mut buf = vec![0u8; 8192];
        let mut consumed = 0usize;
        for _ in 0..256 {
            match fetch(&mut buf) {
                Some(n) if n > 0 => {
                    let n = n.min(buf.len());
                    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                    consumed += n;
                    self.push_chunk(&text);
                    // USVFS 的 SHM 队列每条消息就是一条完整日志记录（spdlog 模板不带换行）；
                    // 因此每次 fetch 的末尾残余也必须立刻归档，不能与下一条消息粘连。
                    self.finish_pending();
                }
                _ => break,
            }
        }
        consumed
    }

    pub fn snapshot(&self) -> LogSnapshot {
        let hooks: Vec<HookDiagnostic> = self.hooks.iter().cloned().collect();
        let suspect_count = hooks.iter().filter(|h| h.suspicious).count();
        LogSnapshot {
            total_lines: self.total_lines,
            log_bytes: self.log_bytes,
            log_write_stopped: self.log_write_stopped,
            hooks,
            suspect_count,
            recent_lines: self.recent.iter().cloned().collect(),
        }
    }

    pub fn total_lines(&self) -> u64 {
        self.total_lines
    }

    pub fn log_bytes(&self) -> u64 {
        self.log_bytes
    }

    pub fn log_write_stopped(&self) -> bool {
        self.log_write_stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("mossc-vfs-log-test-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn parses_existing_hook_lines() {
        let h = parse_hook_line(
            "[2026-12-26 03:00:00.000] [usvfs] [info] existing hook to 1a2b3c4d in usvfs_x64.dll",
        )
        .unwrap();
        assert_eq!(h.address, 0x1A2B_3C4D);
        assert_eq!(h.raw_address, "1a2b3c4d");
        assert_eq!(h.module, "usvfs_x64.dll");
        assert!(!h.suspicious);
    }

    #[test]
    fn flags_known_suspicious_hook_address() {
        let h = parse_hook_line("existing hook to 5541544157535540 in evil.dll").unwrap();
        assert_eq!(h.address, SUSPICIOUS_HOOK_ADDRESS);
        assert!(h.suspicious);
        assert_eq!(h.raw_address, "5541544157535540");
    }

    #[test]
    fn rejects_non_hook_or_malformed_lines() {
        assert!(parse_hook_line("normal log line").is_none());
        assert!(parse_hook_line("existing hook to xyz in a.dll").is_none());
        assert!(parse_hook_line("existing hook to 1234 in ").is_none());
    }

    #[test]
    fn ring_buffers_are_bounded_and_track_suspects() {
        let mut log = SessionLog::with_limits(None, 3, 2, 1024).unwrap();
        for i in 0..5u64 {
            log.push_chunk(&format!("existing hook to {i:x} in mod{i}.dll\n"));
        }
        log.push_chunk("existing hook to 5541544157535540 in bad.dll\n");
        let snap = log.snapshot();
        assert_eq!(snap.total_lines, 6);
        assert_eq!(snap.recent_lines.len(), 3);
        assert_eq!(snap.hooks.len(), 2);
        assert_eq!(snap.hooks[0].address, 4);
        assert_eq!(snap.hooks[1].address, SUSPICIOUS_HOOK_ADDRESS);
        assert_eq!(snap.suspect_count, 1);
    }

    #[test]
    fn drain_treats_each_fetched_message_as_record_boundary() {
        // USVFS 每条 SHM 消息没有换行；消息之间不能粘连，消息内部换行仍拆成多行。
        let chunks = ["first msg without newline", "rld\nexisting hook to a in b.dll", "tail"];
        let mut log = SessionLog::with_limits(None, 16, 16, 1024).unwrap();
        let mut idx = 0usize;
        let consumed = log.drain_with(|buf| {
            if idx >= chunks.len() {
                return None;
            }
            let bytes = chunks[idx].as_bytes();
            buf[..bytes.len()].copy_from_slice(bytes);
            idx += 1;
            Some(bytes.len())
        });
        assert_eq!(consumed, chunks.iter().map(|s| s.len()).sum::<usize>());
        let snap = log.snapshot();
        assert_eq!(snap.total_lines, 4);
        assert_eq!(
            snap.recent_lines,
            vec!["first msg without newline", "rld", "existing hook to a in b.dll", "tail"]
        );
        assert_eq!(snap.hooks.len(), 1);
        assert_eq!(snap.hooks[0].module, "b.dll");
    }

    #[test]
    fn log_file_write_stops_at_cap_but_ring_keeps_draining() {
        let path = temp_file("capped.log");
        let mut log = SessionLog::with_limits(Some(&path), 8, 8, 64).unwrap();
        for i in 0..10 {
            log.push_chunk(&format!("line-{i}-abcdefghij\n"));
        }
        let snap = log.snapshot();
        assert_eq!(snap.total_lines, 10);
        assert_eq!(snap.recent_lines.len(), 8);
        assert!(snap.log_write_stopped);
        assert!(snap.log_bytes <= 64);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), snap.log_bytes);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn default_session_log_writes_lines_to_disk() {
        let path = temp_file("session.log");
        let mut log = SessionLog::new(Some(&path)).unwrap();
        log.push_chunk("first line\nexisting hook to 10 in x.dll\n");
        log.finish_pending();
        assert_eq!(log.total_lines(), 2);
        assert_eq!(log.log_bytes(), std::fs::metadata(&path).unwrap().len());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("existing hook to 10 in x.dll"));
        assert!(!log.log_write_stopped());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}