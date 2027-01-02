//! 可分享的轻量模组清单导出。
//!
//! 导出到 `<数据根>/diagnostics/MOSSC-modlist-<UTC 时间戳>.txt`，内容只包含当前配置档案下：
//! - 已启用的普通模组（名称、优先级、版本、N 网模组 ID）；
//! - 插件顺序（序号、名称、启用/未启用）。
//!
//! 安全边界：不写入任何本机绝对路径、账号、API Key 或 Cookie，便于直接发给他人复现环境。

use std::fs;
use std::path::{Path, PathBuf};

use mossc_core::meta::MetaIni;

use crate::diag_package::{utc_iso_now, utc_stamp, DIAG_DIR};
use crate::model::{mod_id_from_raw, AppState};
use crate::VERSION;

/// 模组清单导出结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModListExportResult {
    pub path: PathBuf,
    pub mods: usize,
    pub plugins: usize,
    pub bytes: u64,
}

fn one_line(value: &str) -> String {
    value
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// 生成清单文本；`mods_dir` 仅用于读取每个启用模组的 `meta.ini`，其路径不会写入文本。
pub fn modlist_text(state: &AppState, mods_dir: &Path) -> String {
    let active_mods: Vec<_> = state
        .mods
        .iter()
        .filter(|m| m.active && m.kind.is_ordinary())
        .collect();
    let mut plugin_rows: Vec<_> = state.plugins.iter().collect();
    plugin_rows.sort_by_key(|p| p.order);
    let active_plugins = plugin_rows.iter().filter(|p| p.active).count();

    let mut lines = vec![
        "MOSSC 模组清单".to_owned(),
        format!("生成时间（UTC）：{}", utc_iso_now()),
        format!("软件版本：{VERSION}"),
        format!("配置档案：{}", one_line(&state.profile_name)),
        format!("已启用模组：{}", active_mods.len()),
        format!(
            "插件顺序：{} 项（其中启用 {} 项）",
            plugin_rows.len(),
            active_plugins
        ),
        String::new(),
        "[已启用模组]（按界面显示顺序：优先级、名称、版本、N 网 ID）".to_owned(),
    ];
    if active_mods.is_empty() {
        lines.push("（无）".to_owned());
    }
    for (index, row) in active_mods.iter().enumerate() {
        let meta = fs::read(mods_dir.join(&row.name).join("meta.ini"))
            .ok()
            .and_then(|bytes| MetaIni::parse(&bytes).ok())
            .map(|doc| doc.meta());
        let version = meta
            .as_ref()
            .and_then(|m| m.version.as_deref())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .or_else(|| row.version.clone())
            .unwrap_or_default();
        let nexus_id = meta
            .as_ref()
            .and_then(|m| mod_id_from_raw(m.modid.as_deref(), m.url.as_deref()))
            .unwrap_or_default();
        lines.push(format!(
            "{}. {} | 优先级 {} | 版本 {} | N 网 ID {}",
            index + 1,
            one_line(&row.name),
            row.priority,
            if version.is_empty() { "-" } else { &version },
            if nexus_id.is_empty() { "-" } else { &nexus_id },
        ));
    }

    lines.extend([
        String::new(),
        "[插件顺序]（* 表示启用）".to_owned(),
    ]);
    if plugin_rows.is_empty() {
        lines.push("（无）".to_owned());
    }
    for row in plugin_rows {
        lines.push(format!(
            "{}. {} | {}",
            row.order,
            one_line(&row.name),
            if row.active { "启用" } else { "未启用" },
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

/// 把清单写入 `<数据根>/diagnostics/`，连续导出不会互相覆盖。
pub fn write_modlist_export(
    data_root: &Path,
    state: &AppState,
    mods_dir: &Path,
) -> Result<ModListExportResult, String> {
    let dir = data_root.join(DIAG_DIR);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("创建诊断目录失败（{}）：{e}", dir.display()))?;
    let text = modlist_text(state, mods_dir);
    let stamp = utc_stamp();
    let mut dest = dir.join(format!("MOSSC-modlist-{stamp}.txt"));
    let mut seq = 2u32;
    while dest.exists() {
        dest = dir.join(format!("MOSSC-modlist-{stamp}-{seq}.txt"));
        seq += 1;
    }
    fs::write(&dest, text.as_bytes())
        .map_err(|e| format!("写入模组清单失败（{}）：{e}", dest.display()))?;
    let active_mods = state
        .mods
        .iter()
        .filter(|m| m.active && m.kind.is_ordinary())
        .count();
    Ok(ModListExportResult {
        path: dest,
        mods: active_mods,
        plugins: state.plugins.len(),
        bytes: text.len() as u64,
    })
}

