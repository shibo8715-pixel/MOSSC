//! MOSSC 卸载程序：移除安装目录、快捷方式与卸载登记，保留用户数据（模组、档案、存档与配置）。
#![windows_subsystem = "windows"]

use std::path::{Path, PathBuf};
use std::process::Command;

/// 与软件本体一致：中文系统显示中文，其余语言一律英文。
fn is_chinese() -> bool {
    mossc_vfs::system_language_hint() == "zh-CN"
}

fn confirm_text() -> &'static str {
    if is_chinese() {
        "确定要卸载 MOSSC 吗？\\n\\n将删除程序文件、桌面与开始菜单快捷方式；\\n您的模组、配置档案、存档与账号配置会保留。"
    } else {
        "Uninstall MOSSC?\\n\\nThis removes program files and desktop/Start menu shortcuts.\\nYour mods, profiles, saves, and account settings will be kept."
    }
}

fn confirm_title() -> &'static str {
    if is_chinese() {
        "卸载 MOSSC"
    } else {
        "Uninstall MOSSC"
    }
}

fn ps_quote_inner(s: &str) -> String {
    s.replace('\'', "''")
}

fn hidden_powershell() -> Command {
    let mut cmd = Command::new("powershell");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_ps(script: &str) -> bool {
    hidden_powershell()
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn install_dir_from_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let tools = exe.parent()?;
    tools.parent().map(Path::to_path_buf)
}

fn main() {
    let Some(install_dir) = install_dir_from_exe() else {
        return;
    };
    let install = install_dir.to_string_lossy().to_string();
    let escaped = ps_quote_inner(&install);

    let confirm_text = ps_quote_inner(confirm_text());
    let confirm_title = ps_quote_inner(confirm_title());
    let confirm = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $r = [System.Windows.Forms.MessageBox]::Show(\
         '{confirm_text}',\
         '{confirm_title}', [System.Windows.Forms.MessageBoxButtons]::OKCancel, [System.Windows.Forms.MessageBoxIcon]::Question); \
         if ($r -ne [System.Windows.Forms.DialogResult]::OK) {{ exit 2 }}"
    );
    if !run_ps(&confirm) {
        return;
    }

    let cleanup_now = format!(
        "Remove-Item -LiteralPath 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MOSSC' -Recurse -Force -ErrorAction SilentlyContinue; \
         foreach ($folder in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {{ \
           if ($folder) {{ Remove-Item -LiteralPath (Join-Path $folder 'MOSSC.lnk') -Force -ErrorAction SilentlyContinue }} \
         }}; \
         $keep = @('tools', 'plugins', 'languages', 'themes', 'data', 'settings.toml', 'settings.toml.autosave'); \
         Get-ChildItem -LiteralPath '{escaped}' -Force -ErrorAction SilentlyContinue | \
           Where-Object {{ $keep -notcontains $_.Name }} | \
           Remove-Item -Recurse -Force -ErrorAction SilentlyContinue; \
         Get-ChildItem -LiteralPath '{escaped}\\tools' -Force -ErrorAction SilentlyContinue | \
           Where-Object {{ $_.Name -ne 'uninstall.exe' }} | \
           Remove-Item -Recurse -Force -ErrorAction SilentlyContinue"
    );
    let _ = run_ps(&cleanup_now);

    let delayed = format!(
        "Start-Sleep -Milliseconds 900; \
         Remove-Item -LiteralPath '{escaped}\\tools' -Recurse -Force -ErrorAction SilentlyContinue; \
         foreach ($name in @('plugins', 'languages', 'themes')) {{ \
           $d = Join-Path '{escaped}' $name; \
           if ((Test-Path -LiteralPath $d) -and -not (Get-ChildItem -LiteralPath $d -Force -ErrorAction SilentlyContinue)) {{ \
             Remove-Item -LiteralPath $d -Force -ErrorAction SilentlyContinue \
           }} \
         }}; \
         if ((Test-Path -LiteralPath '{escaped}') -and -not (Get-ChildItem -LiteralPath '{escaped}' -Force -ErrorAction SilentlyContinue)) {{ \
           Remove-Item -LiteralPath '{escaped}' -Force -ErrorAction SilentlyContinue \
         }}"
    );
    let _ = hidden_powershell()
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &delayed,
        ])
        .spawn();
}