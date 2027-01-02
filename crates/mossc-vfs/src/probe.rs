//! 无害 `cmd.exe` 集成探测：只启动隐藏的临时 cmd，读取映射后的证明文件并核对输出。
//!
//! 不启动 SKSE、游戏或任何真实工具；临时目录默认在探测结束后清理。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::patch::CompatStatus;
use crate::worker::{default_dll_path, SpawnRequest, VfsConfig, VfsDiagnostics, VfsError, VfsMapping, VfsWorker, WaitOutcome};

#[derive(Debug, Clone)]
pub struct ProbeOptions {
    pub dll_path: Option<PathBuf>,
    pub keep_temp: bool,
    pub timeout_ms: u32,
}

impl Default for ProbeOptions {
    fn default() -> Self {
        Self {
            dll_path: None,
            keep_temp: false,
            timeout_ms: 20_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProbeReport {
    pub pid: u32,
    pub compat: CompatStatus,
    pub exit_code: Option<u32>,
    pub timed_out: bool,
    pub marker_verified: bool,
    pub expected_marker: String,
    pub observed_marker: Option<String>,
    pub temp_dir: PathBuf,
    pub temp_dir_cleaned: bool,
    pub diagnostics: VfsDiagnostics,
    pub log_file_exists: bool,
    pub log_file_bytes: u64,
    pub hooks_ok: bool,
    /// 会话日志中成功执行 `inithooks` 的进程数（顶层 cmd + 子 cmd 应至少为 2）。
    pub injected_process_count: usize,
    pub passed: bool,
    pub note: Option<String>,
}

impl ProbeReport {
    pub fn format_summary(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::new();
        let _ = writeln!(s, "MOSSC VFS 集成探测（隐藏 cmd.exe，随后清理临时目录）");
        let _ = writeln!(s, "结果：{}", if self.passed { "通过" } else { "失败" });
        let _ = writeln!(s, "PID：{}", self.pid);
        let _ = writeln!(s, "USVFS 补丁预引导：{}", self.compat);
        match self.exit_code {
            Some(c) => {
                let _ = writeln!(s, "进程退出码：{c}");
            }
            None => {
                let _ = writeln!(s, "进程退出码：无（超时={}）", self.timed_out);
            }
        }
        let _ = writeln!(s, "虚拟映射读取校验：{}", if self.marker_verified { "通过" } else { "失败" });
        if let Some(obs) = &self.observed_marker {
            let _ = writeln!(s, "  期望：{:?}", self.expected_marker);
            let _ = writeln!(s, "  实测：{obs:?}");
        }
        let _ = writeln!(
            s,
            "USVFS 注入进程数：{}（顶层 cmd 与子进程均应完成 inithooks）",
            self.injected_process_count
        );
        let _ = writeln!(
            s,
            "会话日志：{}；累计 {} 行，写盘 {} 字节；钩子 {} 条（可疑 {} 条）",
            if self.log_file_exists { "存在" } else { "缺失" },
            self.diagnostics.total_lines,
            self.diagnostics.log_bytes,
            self.diagnostics.hooks.len(),
            self.diagnostics.suspect_count
        );
        let _ = writeln!(s, "临时目录：{}（已清理={}）", self.temp_dir.display(), self.temp_dir_cleaned);
        if let Some(n) = &self.note {
            let _ = writeln!(s, "备注：{n}");
        }
        if !self.diagnostics.warnings.is_empty() {
            let _ = writeln!(s, "警告：");
            for w in &self.diagnostics.warnings {
                let _ = writeln!(s, "  - {w}");
            }
        }
        s.trim_end().to_string()
    }

    pub fn cli_exit_code(&self) -> i32 {
        if self.passed { 0 } else { 1 }
    }
}

fn unique_probe_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("mossc-vfs-probe-{}-{nanos}", std::process::id()))
}

pub fn run_probe(options: &ProbeOptions) -> Result<ProbeReport, VfsError> {
    let temp = unique_probe_dir();
    let dll_path = options.dll_path.clone().unwrap_or_else(default_dll_path);
    // 与正式启动链路保持一致：通过 runtime_dll_for 使用已打兼容补丁的运行副本。
    let dll_path = crate::patch::runtime_dll_for(&dll_path);
    let result = run_probe_inner(options, &dll_path, &temp);
    match result {
        Ok(mut report) => {
            if !options.keep_temp {
                let _ = fs::remove_dir_all(&temp);
            }
            report.temp_dir_cleaned = !temp.exists();
            Ok(report)
        }
        Err(e) => {
            if !options.keep_temp {
                let _ = fs::remove_dir_all(&temp);
            }
            Err(e)
        }
    }
}

fn run_probe_inner(
    options: &ProbeOptions,
    dll_path: &Path,
    temp: &Path,
) -> Result<ProbeReport, VfsError> {
    let game_dir = temp.join("game");
    let game_data = game_dir.join("Data");
    let mod_dir = temp.join("mod").join("ProbeMod");
    let out_dir = temp.join("out");
    let log_dir = temp.join("logs");
    fs::create_dir_all(&game_data)?;
    fs::create_dir_all(&mod_dir)?;
    fs::create_dir_all(&out_dir)?;
    fs::create_dir_all(&log_dir)?;

    let expected_marker = format!("MOSSC-VFS-PROBE-OK-{}", std::process::id());
    fs::write(mod_dir.join("proof.txt"), &expected_marker)?;

    let dest_dir = game_data.join("ProbeMod");
    let observed_path = out_dir.join("observed.txt");

    let log_path = log_dir.join("usvfs-session.log");
    let config = VfsConfig::new(Some(log_path.clone()))
        .with_dll(dll_path.to_path_buf())
        .with_instance_name(format!("mossc_probe_{}", std::process::id()));
    let mut worker = VfsWorker::new(config)?;
    worker.update_mappings(&[VfsMapping::directory(&mod_dir, &dest_dir, 8)])?;

    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let cmd_exe = PathBuf::from(system_root).join("System32").join("cmd.exe");
    if !cmd_exe.is_file() {
        return Err(VfsError(format!("找不到隐藏探测所需的 cmd.exe：{}", cmd_exe.display())));
    }
    // 顶层 cmd 再启动一个子 cmd 执行映射读取，用于覆盖 USVFS 自动注入子进程的路径
    //（与 SKSE loader → SkyrimSE.exe 相同的注入链路）。使用相对路径避免嵌套引号问题。
    let arguments = format!(
        "/D /S /C \"\"{}\" /D /S /C type ..\\game\\Data\\ProbeMod\\proof.txt > observed.txt\"",
        cmd_exe.display()
    );
    let request = SpawnRequest::new(&cmd_exe, arguments)
        .working_dir(&out_dir)
        .hidden(true);
    let spawned = worker.spawn(request)?;
    let pid = spawned.pid();
    let compat = spawned.compat();

    let mut timed_out = false;
    let mut exit_code = None;
    match spawned.wait(options.timeout_ms)? {
        WaitOutcome::Exited(code) => exit_code = Some(code),
        WaitOutcome::TimedOut => {
            timed_out = true;
            let _ = spawned.terminate(1);
        }
    }

    // 给日志排空一点时间，再取快照并关闭会话。
    std::thread::sleep(std::time::Duration::from_millis(60));
    let diagnostics = worker.diagnostics()?;
    worker.shutdown();
    drop(spawned);

    let observed_marker = fs::read_to_string(&observed_path).ok();
    let marker_verified = observed_marker.as_deref() == Some(expected_marker.as_str());
    let log_meta = fs::metadata(&log_path).ok();
    let log_file_exists = log_meta.is_some();
    let log_file_bytes = log_meta.map(|m| m.len()).unwrap_or(0);
    let hooks_ok = !diagnostics.hooks.is_empty() && diagnostics.suspect_count == 0;
    let injected_process_count = diagnostics
        .recent_lines
        .iter()
        .filter(|line| line.contains("inithooks called "))
        .count();

    let mut note = None;
    if compat != CompatStatus::Applied {
        note = Some(format!("USVFS 运行期兼容状态不是 Applied：{compat}"));
    } else if !marker_verified {
        note = Some("虚拟映射读取校验失败（cmd 未读到映射后的 proof.txt）".to_string());
    } else if injected_process_count < 2 {
        note = Some(format!(
            "子进程未完成 USVFS 注入：仅检测到 {injected_process_count} 个 inithooks 进程"
        ));
    } else if !hooks_ok {
        note = Some(format!(
            "钩子诊断异常：hooks={} suspect={}",
            diagnostics.hooks.len(),
            diagnostics.suspect_count
        ));
    } else if !log_file_exists || log_file_bytes == 0 || diagnostics.total_lines == 0 {
        note = Some("会话日志为空或缺失".to_string());
    }

    let passed = compat == CompatStatus::Applied
        && exit_code == Some(0)
        && !timed_out
        && marker_verified
        && injected_process_count >= 2
        && diagnostics.suspect_count == 0
        && hooks_ok
        && log_file_exists
        && log_file_bytes > 0
        && diagnostics.total_lines > 0;

    Ok(ProbeReport {
        pid,
        compat,
        exit_code,
        timed_out,
        marker_verified,
        expected_marker,
        observed_marker,
        temp_dir: temp.to_path_buf(),
        temp_dir_cleaned: false,
        diagnostics,
        log_file_exists,
        log_file_bytes,
        hooks_ok,
        injected_process_count,
        passed,
        note,
    })
}