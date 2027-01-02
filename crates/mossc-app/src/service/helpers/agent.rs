//! 外部 Agent 请求解析、启动与日志收集。

use super::super::*;
use crate::model::{GameIniFile, OrderBackupKind};

pub fn agent_error_json(message: &str) -> String {
    format!("{{\"ok\":false,\"error\":{}}}", agent::json_string(message))
}

pub fn agent_req_i64(req: &crate::download::JsonValue, key: &str) -> Result<i64, String> {
    req.get(key)
        .and_then(|v| v.as_f64())
        .map(|n| n.round() as i64)
        .ok_or_else(|| format!("缺少数字字段 {key}"))
}

pub fn agent_req_bool(req: &crate::download::JsonValue, key: &str) -> Result<bool, String> {
    match req.get(key) {
        Some(crate::download::JsonValue::Bool(b)) => Ok(*b),
        _ => Err(format!("缺少布尔字段 {key}")),
    }
}

pub fn agent_req_str(req: &crate::download::JsonValue, key: &str) -> Result<String, String> {
    req.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned())
        .ok_or_else(|| format!("缺少字符串字段 {key}"))
}

pub fn agent_req_opt_str(req: &crate::download::JsonValue, key: &str) -> Option<String> {
    req.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned())
}

pub fn agent_req_usize(req: &crate::download::JsonValue, key: &str) -> Result<usize, String> {
    let n = agent_req_i64(req, key)?;
    usize::try_from(n).map_err(|_| format!("字段 {key} 不能为负数"))
}

pub fn agent_req_u64(req: &crate::download::JsonValue, key: &str) -> Result<u64, String> {
    let n = agent_req_i64(req, key)?;
    u64::try_from(n).map_err(|_| format!("字段 {key} 不能为负数"))
}

pub fn agent_req_u32(req: &crate::download::JsonValue, key: &str) -> Result<u32, String> {
    let n = agent_req_i64(req, key)?;
    u32::try_from(n).map_err(|_| format!("字段 {key} 超出 u32 范围"))
}

pub fn agent_req_i64_vec(req: &crate::download::JsonValue, key: &str) -> Result<Vec<i64>, String> {
    let arr = req
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("缺少数组字段 {key}"))?;
    arr.iter()
        .map(|v| {
            v.as_f64()
                .map(|n| n.round() as i64)
                .ok_or_else(|| format!("数组字段 {key} 包含非数字项"))
        })
        .collect()
}

pub fn agent_req_str_vec(req: &crate::download::JsonValue, key: &str) -> Result<Vec<String>, String> {
    let arr = req
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("缺少数组字段 {key}"))?;
    arr.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("数组字段 {key} 包含非字符串项"))
        })
        .collect()
}

fn agent_req_game_ini(req: &crate::download::JsonValue) -> Result<GameIniFile, String> {
    match req.get("file").and_then(|v| v.as_str()).unwrap_or("") {
        "skyrim" | "Skyrim.ini" => Ok(GameIniFile::Skyrim),
        "skyrimports" | "skyrimprefs" | "SkyrimPrefs.ini" => Ok(GameIniFile::SkyrimPrefs),
        "skyrimcustom" | "SkyrimCustom.ini" => Ok(GameIniFile::SkyrimCustom),
        other => Err(format!("不支持的 file：{other}（可用 skyrim / skyrimports / skyrimcustom）")),
    }
}

fn agent_req_extension_kind(req: &crate::download::JsonValue) -> Result<ExtensionKind, String> {
    match req.get("kind").and_then(|v| v.as_str()).unwrap_or("") {
        "theme" => Ok(ExtensionKind::Theme),
        "language" => Ok(ExtensionKind::Language),
        "plugin" => Ok(ExtensionKind::Plugin),
        other => Err(format!("不支持的 kind：{other}（可用 theme / language / plugin）")),
    }
}

fn agent_req_install_mode(req: &crate::download::JsonValue) -> Result<InstallMode, String> {
    match req.get("mode").and_then(|v| v.as_str()).unwrap_or("new") {
        "new" => Ok(InstallMode::New),
        "replace" => Ok(InstallMode::Replace),
        "merge" | "overwrite" => Ok(InstallMode::Merge),
        other => Err(format!("不支持的 mode：{other}（可用 new / replace / merge）")),
    }
}

fn agent_req_order_backup_kind(req: &crate::download::JsonValue) -> Result<OrderBackupKind, String> {
    match req.get("kind").and_then(|v| v.as_str()).unwrap_or("") {
        "mods" | "mod" => Ok(OrderBackupKind::Mods),
        "plugins" | "plugin" => Ok(OrderBackupKind::Plugins),
        other => Err(format!("不支持的 kind：{other}（可用 mods / plugins）")),
    }
}

/// 外部 Agent 全量业务命令 JSON → [`AppCommand`]。
///
/// 用户手动连接 Agent 后，通道开放完整数据接管；这里覆盖模组/插件排序、档案与实例、安装、
/// 下载、存档、工具、扩展、设置与诊断等现有业务命令（文件选择器与系统外壳打开类命令除外）。
pub fn agent_command_from_json(req: &crate::download::JsonValue) -> Result<AppCommand, String> {
    let command = req
        .get("command")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "缺少字符串字段 command".to_owned())?;
    let cmd = match command {
        // 基础 / 历史
        "refresh" => AppCommand::Refresh,
        "undo" | "undo_history" => AppCommand::UndoHistory,
        "redo" | "redo_history" => AppCommand::RedoHistory,
        "load_settings" => AppCommand::LoadSettings,
        "export_diagnostics" => AppCommand::ExportDiagnostics,
        "export_mod_list" => AppCommand::ExportModList,
        "check_nexus_connection" => AppCommand::CheckNexusConnection,
        "enter_safe_mode" => AppCommand::EnterSafeMode {
            reason: agent_req_opt_str(req, "reason")
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Agent 请求进入安全模式".into()),
        },
        "exit_safe_mode" => AppCommand::ExitSafeMode,
        "set_theme" => AppCommand::SetTheme(agent_req_str_any(req, &["theme", "name"])?),
        "set_language" => AppCommand::SetLanguage(agent_req_str_any(req, &["language", "name"])?),
        "save_settings" => AppCommand::SaveSettings {
            mods_dir: agent_req_str(req, "mods_dir")?,
            overwrite_dir: agent_req_str(req, "overwrite_dir")?,
            instance_ini: agent_req_str(req, "instance_ini")?,
            theme: agent_req_str(req, "theme")?,
            language: agent_req_str(req, "language")?,
            nexus_username: agent_req_opt_str(req, "nexus_username").unwrap_or_default(),
            nexus_api_key: agent_req_opt_str(req, "nexus_api_key").unwrap_or_default(),
            show_download_details: agent_req_bool(req, "show_download_details")?,
            compact_download_list: agent_req_bool(req, "compact_download_list")?,
            collapse_separators_on_start: agent_req_bool(req, "collapse_separators_on_start")?,
            show_unmanaged_mods: agent_req_bool(req, "show_unmanaged_mods")?,
            show_dirty_plugin_flags: agent_req_bool(req, "show_dirty_plugin_flags")?,
        },
        "set_warning_ignored" => AppCommand::SetWarningIgnored {
            key: agent_req_str(req, "key")?,
            ignored: agent_req_bool(req, "ignored")?,
        },
        // 配置档案
        "load_profile_manager" => AppCommand::LoadProfileManager,
        "switch_profile" => AppCommand::SwitchProfile(agent_req_str(req, "name")?),
        "create_profile" => AppCommand::CreateProfile {
            name: agent_req_str(req, "name")?,
        },
        "copy_profile" => AppCommand::CopyProfile {
            source: agent_req_str(req, "source")?,
            name: agent_req_str(req, "name")?,
        },
        "rename_profile" => AppCommand::RenameProfile {
            old: agent_req_str(req, "old")?,
            new: agent_req_str(req, "new")?,
        },
        "remove_profile" | "delete_profile" => {
            AppCommand::RemoveProfile(agent_req_str(req, "name")?)
        }
        "update_profile_settings" => AppCommand::UpdateProfileSettings {
            profile: agent_req_str(req, "profile")?,
            local_saves: agent_req_bool(req, "local_saves")?,
            local_settings: agent_req_bool(req, "local_settings")?,
            automatic_archive_invalidation: agent_req_bool(
                req,
                "automatic_archive_invalidation",
            )?,
        },
        // 实例与游戏 INI
        "load_instance_manager" => AppCommand::LoadInstanceManager,
        "create_instance" => AppCommand::CreateInstance {
            name: agent_req_str(req, "name")?,
            data_dir: agent_req_str(req, "data_dir")?,
            game_path: agent_req_str(req, "game_path")?,
        },
        "rename_instance" => AppCommand::RenameInstance {
            ini_path: agent_req_str(req, "ini_path")?,
            new_name: agent_req_str(req, "new_name")?,
        },
        "delete_instance" => AppCommand::DeleteInstance(agent_req_str(req, "ini_path")?),
        "switch_instance" => AppCommand::SwitchInstance(agent_req_str(req, "ini_path")?),
        "update_instance_game_path" => AppCommand::UpdateInstanceGamePath {
            ini_path: agent_req_str(req, "ini_path")?,
            game_path: agent_req_str(req, "game_path")?,
        },
        "load_game_ini" => AppCommand::LoadGameIni {
            file: agent_req_game_ini(req)?,
        },
        "save_game_ini" => AppCommand::SaveGameIni {
            file: agent_req_game_ini(req)?,
            content: agent_req_str(req, "content")?,
        },
        "import_mo2_instance" => AppCommand::ImportMo2Instance {
            source: agent_req_str(req, "source")?,
            thorough: req
                .get("thorough")
                .and_then(|v| match v {
                    crate::download::JsonValue::Bool(b) => Some(*b),
                    _ => None,
                })
                .unwrap_or(false),
        },
        // 模组读取 / 排序 / 启停 / 分组
        "load_mod_info" => AppCommand::LoadModInfo(agent_req_i64(req, "id")?),
        "load_meta" => AppCommand::LoadMeta(agent_req_i64(req, "id")?),
        "toggle_mod" => AppCommand::ToggleMod(agent_req_i64(req, "id")?),
        "set_mod_enabled" => AppCommand::SetModsEnabled {
            ids: vec![agent_req_i64(req, "id")?],
            enabled: agent_req_bool(req, "enabled")?,
        },
        "set_all_mods_enabled" => AppCommand::SetAllModsEnabled(agent_req_bool(req, "enabled")?),
        "set_mods_enabled" => AppCommand::SetModsEnabled {
            ids: agent_req_i64_vec(req, "ids")?,
            enabled: agent_req_bool(req, "enabled")?,
        },
        "move_mod" => AppCommand::MoveMod {
            from: agent_req_i64(req, "from")?,
            to: agent_req_i64(req, "to")?,
        },
        "move_mods" => AppCommand::MoveMods {
            ids: agent_req_i64_vec(req, "ids")?,
            to: agent_req_i64(req, "to")?,
        },
        "move_mods_to_group" => AppCommand::MoveModsToGroup {
            ids: agent_req_i64_vec(req, "ids")?,
            separator_id: agent_req_i64(req, "separator_id")?,
        },
        "toggle_separator" => AppCommand::ToggleSeparator(agent_req_i64(req, "id")?),
        "create_mod" => AppCommand::CreateMod {
            name: agent_req_str(req, "name")?,
        },
        "create_separator" => AppCommand::CreateSeparator(agent_req_str(req, "name")?),
        "rename_separator" => AppCommand::RenameSeparator {
            id: agent_req_i64(req, "id")?,
            name: agent_req_str(req, "name")?,
        },
        "remove_separator" => AppCommand::RemoveSeparator(agent_req_i64(req, "id")?),
        "set_separator_mods_enabled" => AppCommand::SetSeparatorModsEnabled {
            id: agent_req_i64(req, "id")?,
            enabled: agent_req_bool(req, "enabled")?,
        },
        "rename_mod" => AppCommand::RenameMod {
            id: agent_req_i64(req, "id")?,
            name: agent_req_str(req, "name")?,
        },
        "uninstall_mod" => AppCommand::UninstallMods(vec![agent_req_i64(req, "id")?]),
        "uninstall_mods" => AppCommand::UninstallMods(agent_req_i64_vec(req, "ids")?),
        "backup_mod" => AppCommand::BackupMod(agent_req_i64(req, "id")?),
        "reinstall_mod" => AppCommand::ReinstallMod(agent_req_i64(req, "id")?),
        // 插件与排序
        "toggle_plugin" => AppCommand::TogglePlugin(agent_req_str_any(req, &["name", "plugin"])?),
        "set_plugin_enabled" => AppCommand::SetPluginsEnabled {
            names: vec![agent_req_str_any(req, &["name", "plugin"])?],
            enabled: agent_req_bool(req, "enabled")?,
        },
        "set_plugins_enabled" => AppCommand::SetPluginsEnabled {
            names: agent_req_str_vec_any(req, &["names", "plugins"])?,
            enabled: agent_req_bool(req, "enabled")?,
        },
        "move_plugin" => AppCommand::MovePlugin {
            from: agent_req_usize(req, "from")?,
            to: agent_req_usize(req, "to")?,
        },
        "move_plugins" => AppCommand::MovePlugins {
            names: agent_req_str_vec_any(req, &["names", "plugins"])?,
            to: agent_req_usize(req, "to")?,
        },
        "set_plugin_optional" => AppCommand::SetPluginOptional {
            mod_id: agent_req_i64(req, "mod_id")?,
            plugin: agent_req_str_any(req, &["plugin", "name"])?,
            optional: agent_req_bool(req, "optional")?,
        },
        "save_meta" => AppCommand::SaveMeta {
            id: agent_req_i64(req, "id")?,
            version: agent_req_opt_str(req, "version").unwrap_or_default(),
            notes: agent_req_opt_str(req, "notes").unwrap_or_default(),
        },
        "backup_mod_order" => AppCommand::BackupModOrder,
        "restore_mod_order" => AppCommand::RestoreModOrder,
        "backup_plugin_order" => AppCommand::BackupPluginOrder,
        "restore_plugin_order" => AppCommand::RestorePluginOrder,
        "load_order_backups" => AppCommand::LoadOrderBackups(agent_req_order_backup_kind(req)?),
        "restore_mod_order_backup" => {
            AppCommand::RestoreModOrderBackup(agent_req_str(req, "file_name")?)
        }
        "restore_plugin_order_backup" => {
            AppCommand::RestorePluginOrderBackup(agent_req_str(req, "file_name")?)
        }
        // 安装 / 封装包 / BSA
        "preview_install" => AppCommand::PreviewInstall(agent_req_str(req, "path")?),
        "preview_install_folder" => AppCommand::PreviewInstallFolder(agent_req_str(req, "path")?),
        "preview_install_archive" => AppCommand::PreviewInstallArchive(agent_req_str(req, "path")?),
        "preview_reinstall" => AppCommand::PreviewReinstall(agent_req_str(req, "name")?),
        "toggle_install_option" => AppCommand::ToggleInstallOption {
            step: agent_req_usize(req, "step")?,
            group: agent_req_usize(req, "group")?,
            plugin: agent_req_usize(req, "plugin")?,
        },
        "confirm_install" => AppCommand::ConfirmInstall {
            mode: agent_req_install_mode(req)?,
            name: agent_req_opt_str(req, "name"),
        },
        "cancel_install" => AppCommand::CancelInstall,
        "extract_bsa" => AppCommand::ExtractBsa(agent_req_str(req, "path")?),
        "pack_bsa" => AppCommand::PackBsa(agent_req_str(req, "path")?),
        "install_plugin_folder" => {
            AppCommand::InstallPluginFolder(agent_req_str(req, "path")?)
        }
        "install_extension_file" => AppCommand::InstallExtensionFile {
            kind: agent_req_extension_kind(req)?,
            path: agent_req_str(req, "path")?,
        },
        // 下载 / 更新 / Overwrite
        "handle_nxm_link" => AppCommand::HandleNxmLink(agent_req_str(req, "url")?),
        "cancel_download" => AppCommand::CancelDownload(agent_req_u64(req, "task_id")?),
        "retry_download" => AppCommand::RetryDownload(agent_req_u64(req, "task_id")?),
        "dismiss_download_task" => AppCommand::DismissDownloadTask(agent_req_u64(req, "task_id")?),
        "delete_download" => AppCommand::DeleteDownload(agent_req_str(req, "name")?),
        "load_download_info" => AppCommand::LoadDownloadInfo(agent_req_str(req, "name")?),
        "set_download_options" => AppCommand::SetDownloadOptions {
            speed_limit_kbps: agent_req_u32(req, "speed_limit_kbps")?,
            retry_count: agent_req_u32(req, "retry_count")?,
            max_concurrent: agent_req_u32(req, "max_concurrent")?,
        },
        "check_mod_update" => AppCommand::CheckModUpdates(agent_req_i64(req, "id")?),
        "check_mods_updates" => {
            AppCommand::CheckModsUpdates(agent_req_i64_vec(req, "ids")?)
        }
        "check_all_mod_updates" => AppCommand::CheckAllModUpdates,
        "clean_overwrite" => AppCommand::CleanOverwrite,
        "load_overwrite_entries" => AppCommand::LoadOverwriteEntries,
        "move_overwrite_data" => AppCommand::MoveOverwriteData {
            entries: agent_req_str_vec(req, "entries")?,
            target_mod: agent_req_str(req, "target_mod")?,
        },
        // 存档
        "load_save_info" => AppCommand::LoadSaveInfo(agent_req_str(req, "path")?),
        "backup_saves" => AppCommand::BackupSaves,
        "restore_save_backup" => AppCommand::RestoreSaveBackup(agent_req_str(req, "name")?),
        "delete_save" => AppCommand::DeleteSave(agent_req_str(req, "path")?),
        // 可执行程序 / 启动 / 工具插件
        "load_executable_editor" => AppCommand::LoadExecutableEditor(agent_req_usize(req, "index")?),
        "new_executable" => AppCommand::NewExecutable {
            binary: agent_req_opt_str(req, "binary"),
        },
        "new_executable_from_data" => AppCommand::NewExecutableFromData {
            path: agent_req_str(req, "path")?,
            source: agent_req_str(req, "source")?,
        },
        "add_executable" => AppCommand::AddExecutable {
            title: agent_req_str(req, "title")?,
            binary: agent_req_str(req, "binary")?,
            arguments: agent_req_opt_str(req, "arguments").unwrap_or_default(),
            working_directory: agent_req_opt_str(req, "working_directory").unwrap_or_default(),
            output_mod: agent_req_opt_str(req, "output_mod"),
        },
        "remove_executable" => AppCommand::RemoveExecutable(agent_req_usize(req, "index")?),
        "save_executable" => AppCommand::SaveExecutable {
            index: agent_req_usize(req, "index")?,
            title: agent_req_str(req, "title")?,
            binary: agent_req_str(req, "binary")?,
            arguments: agent_req_opt_str(req, "arguments").unwrap_or_default(),
            working_directory: agent_req_opt_str(req, "working_directory").unwrap_or_default(),
            output_mod: agent_req_opt_str(req, "output_mod"),
        },
        "select_executable" => AppCommand::SelectExecutable(agent_req_usize(req, "index")?),
        "run" => AppCommand::Run,
        "launch_confirmed" => AppCommand::LaunchConfirmed,
        "request_launch_diagnostics" => AppCommand::RequestLaunchDiagnostics,
        "run_tool_plugin" => AppCommand::RunToolPlugin(agent_req_str(req, "id")?),
        // 数据页读取 / 配置读取
        "load_data_preview" => AppCommand::LoadDataPreview {
            path: agent_req_str(req, "path")?,
            source: agent_req_str(req, "source")?,
        },
        other => return Err(format!("不支持的 command：{other}")),
    };
    Ok(cmd)
}

fn agent_req_str_any(req: &crate::download::JsonValue, keys: &[&str]) -> Result<String, String> {
    for key in keys {
        if let Some(v) = req.get(key).and_then(|v| v.as_str()) {
            return Ok(v.to_owned());
        }
    }
    Err(format!("缺少字符串字段 {}", keys.join(" 或 ")))
}

fn agent_req_str_vec_any(
    req: &crate::download::JsonValue,
    keys: &[&str],
) -> Result<Vec<String>, String> {
    for key in keys {
        if let Some(v) = req.get(key).and_then(|v| v.as_array()) {
            return v
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| format!("数组字段 {key} 包含非字符串项"))
                })
                .collect();
        }
    }
    Err(format!("缺少数组字段 {}", keys.join(" 或 ")))
}

/// 唤醒外部桌面 Agent：工作目录设为程序所在目录；Windows 下隐藏可能附带的控制台窗口。
pub fn spawn_gui_agent(cmd: &mut Command, exe: &str) -> io::Result<std::process::Child> {
    if let Some(parent) = Path::new(exe).parent() {
        cmd.current_dir(parent);
    }
    crate::platform::hide_console(cmd);
    cmd.spawn()
}

/// 读取管理器根目录 `logs` 下最近日志尾部（调用方传入实际日志目录）。
pub fn collect_recent_log_tails(logs_dir: &Path) -> Vec<(String, u64, String)> {
    let mut entries: Vec<(String, u64, SystemTime)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&logs_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            entries.push((
                name.to_owned(),
                meta.len(),
                meta.modified().unwrap_or(UNIX_EPOCH),
            ));
        }
    }
    entries.sort_by(|a, b| b.2.cmp(&a.2));
    entries.truncate(5);
    entries
        .into_iter()
        .map(|(name, size, _)| {
            let path = logs_dir.join(&name);
            let bytes = fs::read(&path).unwrap_or_default();
            let start = bytes.len().saturating_sub(12_000);
            let text = String::from_utf8_lossy(&bytes[start..]);
            let lines: Vec<&str> = text.lines().collect();
            let tail_start = lines.len().saturating_sub(80);
            let tail: String = lines[tail_start..].join("\n");
            let tail: String = tail.chars().take(8000).collect();
            (name, size, tail)
        })
        .collect()
}
