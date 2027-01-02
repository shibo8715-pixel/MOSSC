//! Windows 平台命令与外部打开统一入口。
//!
//! 以前各处重复声明 `CREATE_NO_WINDOW` 并用 `cmd /C start` 打开链接/文件；这里统一封装：
//! - 控制台程序统一隐藏窗口；
//! - 打开链接/文件统一走 `rundll32 url.dll,FileProtocolHandler`，避免 `cmd /C start` 的二次解析与引号问题；
//! - 读取系统版本统一走隐藏的 `cmd /C ver`。

use std::ffi::OsStr;
use std::io;
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 给子进程附加 Windows `CREATE_NO_WINDOW`；非 Windows 平台为空操作。
pub(crate) fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// 构造隐藏控制台窗口的命令。
pub(crate) fn hidden_command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    hide_console(&mut cmd);
    cmd
}

/// 用系统默认关联程序打开 URL 或本地文件。
#[cfg(windows)]
pub(crate) fn open_with_default_handler(target: &OsStr) -> io::Result<Child> {
    hidden_command("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

#[cfg(not(windows))]
pub(crate) fn open_with_default_handler(target: &OsStr) -> io::Result<Child> {
    let _ = target;
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "当前平台不支持自动打开外部资源",
    ))
}

/// 通过系统自带 `ver` 命令读取 Windows 版本文本；失败返回 `None`。
pub(crate) fn windows_version_text() -> Option<String> {
    #[cfg(windows)]
    {
        let output = hidden_command("cmd")
            .args(["/C", "ver"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_owned)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_command_preserves_program_name() {
        let cmd = hidden_command("cmd");
        assert_eq!(cmd.get_program(), OsStr::new("cmd"));
    }
}