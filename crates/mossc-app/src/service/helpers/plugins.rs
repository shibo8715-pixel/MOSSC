//! 插件统计、插件行构造与工具插件环境注入。

use super::super::*;

pub fn apply_plugin_env(
    cmd: &mut Command,
    root: &Path,
    app_root: &Path,
    state: &AppState,
    plugin: &ToolPluginInfo,
) {
    cmd.env("MOSSC_PLUGIN_API", "1")
        .env("MOSSC_DATA_ROOT", root)
        .env("MOSSC_APP_ROOT", app_root)
        .env("MOSSC_THEMES_DIR", app_root.join("themes"))
        .env("MOSSC_GAME_DIR", &state.game_path)
        .env("MOSSC_MODS_DIR", &state.mods_dir)
        .env("MOSSC_OVERWRITE_DIR", &state.overwrite_dir)
        .env("MOSSC_DOWNLOADS_DIR", root.join("downloads"))
        .env("MOSSC_PROFILE", &state.profile_name)
        .env("MOSSC_PROFILE_DIR", &state.profile_dir)
        .env("MOSSC_PLUGIN_DIR", &plugin.dir)
        .env("MOSSC_SELECTED_EXECUTABLE", &state.selected_executable_title)
        // 让原生插件弹窗沿用主程序当前主题/语言（插件据此选择同一套配色与文案）。
        .env("MOSSC_THEME", &state.theme)
        .env("MOSSC_DARK", if state.theme == "dark" { "1" } else { "0" })
        .env("MOSSC_LANGUAGE", &state.language);
}

/// 模组目录根层的插件文件名（不区分大小写去重，按名称排序）。
pub fn top_level_plugins(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| PluginExt::from_name(n).is_some())
        .collect();
    out.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    out
}

pub fn compute_plugin_stats(entries: &[PluginEntry]) -> PluginListStats {
    let mut stats = PluginListStats {
        total: entries.len(),
        ..Default::default()
    };
    for e in entries {
        if e.explicit_active {
            stats.explicit_active += 1;
        }
        if e.forced_load {
            stats.forced_load += 1;
        }
        if e.forced_enabled {
            stats.forced_enabled += 1;
        }
        if e.explicit_listed && !e.effective_active && !e.forced_load && !e.forced_enabled {
            stats.disabled += 1;
        }
        if e.effective_active {
            stats.effective_active += 1;
        }
        match e.ext {
            Some(PluginExt::Esm) => stats.esm += 1,
            Some(PluginExt::Esp) => stats.esp += 1,
            Some(PluginExt::Esl) => stats.esl += 1,
            None => {}
        }
        if e.is_espfe {
            stats.espfe += 1;
        }
        if e.header_error.is_some() {
            stats.header_errors += 1;
        }
        if e.missing_file {
            stats.missing_files += 1;
        }
        if !e.missing_masters.is_empty() {
            stats.missing_masters += 1;
        }
    }
    stats
}

pub fn plugin_row_from_entry(e: &PluginEntry, order: usize, source_mod: Option<String>) -> PluginRow {
    let mut badges: Vec<String> = Vec::new();
    if let Some(ext) = e.ext {
        badges.push(ext.as_str().to_uppercase());
    }
    if e.is_espfe {
        badges.push("ESPFE".into());
    }
    if e.forced_load {
        badges.push("强制加载".into());
    }
    if e.forced_enabled {
        badges.push("强制启用".into());
    }
    if e.missing_file {
        badges.push("缺失文件".into());
    }
    if !e.missing_masters.is_empty() {
        badges.push("缺 Master".into());
    }
    if e.header_error.is_some() {
        badges.push("头错误".into());
    }
    let mut parts: Vec<String> = Vec::new();
    if let Some(idx) = &e.runtime_index {
        parts.push(idx.clone());
    } else {
        parts.push("未生效".into());
    }
    if let Some(ext) = e.ext {
        parts.push(ext.as_str().to_uppercase());
    }
    parts.push(if e.effective_active { "启用".into() } else { "禁用".into() });
    match &source_mod {
        Some(m) => parts.push(format!("来源：{m}")),
        None => {
            if e.path.is_some() {
                parts.push("来源：游戏本体 Data".into());
            }
        }
    }
    if e.missing_file {
        parts.push("磁盘缺失".into());
    }
    if !e.missing_masters.is_empty() {
        parts.push(format!("缺失 Master：{}", e.missing_masters.join("、")));
    }
    if let Some(err) = &e.header_error {
        parts.push(format!("头错误：{err}"));
    }
    let badge = if badges.is_empty() {
        None
    } else {
        Some(badges.join(" · "))
    };
    PluginRow {
        dirty: None,
        name: e.name.clone(),
        detail: parts.join(" · "),
        order,
        badge,
        badges,
        active: e.effective_active,
        forced: e.forced_load || e.forced_enabled,
        missing: e.missing_file,
        mod_index: e.runtime_index.clone(),
        source_mod,
        related: false,
        ext: e.ext.map(|x| x.as_str().to_ascii_uppercase()).unwrap_or_default(),
        is_master: e.is_master,
        is_light: e.is_light,
        is_espfe: e.is_espfe,
        forced_load: e.forced_load,
        forced_enabled: e.forced_enabled,
        explicit_listed: e.explicit_listed,
        explicit_active: e.explicit_active,
        missing_masters: e.missing_masters.clone(),
        header_error: e.header_error.clone(),
        masters: e
            .header
            .as_ref()
            .map(|h| h.masters.clone())
            .unwrap_or_default(),
        form_version: e
            .header
            .as_ref()
            .map(|h| h.form_version)
            .filter(|v| *v > 0),
        hedr_version: e
            .header
            .as_ref()
            .filter(|h| h.version > 0.0)
            .map(|h| (h.version * 1000.0).round() as u32),
    }
}

pub fn resolve_selected_executable(executables: &[ExecutableInfo], title: &str) -> Option<usize> {
    if executables.is_empty() {
        return None;
    }
    if !title.is_empty() {
        if let Some(i) = executables.iter().position(|e| e.title == title) {
            return Some(i);
        }
        if let Some(i) = executables
            .iter()
            .position(|e| e.title.eq_ignore_ascii_case(title))
        {
            return Some(i);
        }
    }
    executables
        .iter()
        .position(|e| e.title.eq_ignore_ascii_case("SKSE"))
        .or(Some(0))
}
