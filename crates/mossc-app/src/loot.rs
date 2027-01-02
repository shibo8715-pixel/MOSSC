//! LOOT 脏插件标志（只读解析 LOOT 的 masterlist.yaml / userlist.yaml）。
//!
//! 只提取 `plugins:` 下每个插件的 `dirty:` 条目中的 `itm` / `udr` / `nav` 计数，
//! 用于在插件列表上给出与 LOOT 一致的“脏插件（建议用 SSEEdit 清理）”提示；
//! 不修改 LOOT 文件，也不运行 LOOT 本身。

use std::collections::HashMap;
use std::path::PathBuf;

/// 单个插件的脏标志汇总（多个 CRC 条目取最大计数）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirtyInfo {
    pub itm: u32,
    pub udr: u32,
    pub nav: u32,
}

impl DirtyInfo {
    pub fn any(&self) -> bool {
        self.itm > 0 || self.udr > 0 || self.nav > 0
    }

    /// 界面/徽章文案。
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.itm > 0 {
            parts.push(format!("ITM {}", self.itm));
        }
        if self.udr > 0 {
            parts.push(format!("UDR {}", self.udr));
        }
        if self.nav > 0 {
            parts.push(format!("NAV {}", self.nav));
        }
        if parts.is_empty() {
            "需要清理".into()
        } else {
            parts.join(" / ")
        }
    }
}

fn unquote(raw: &str) -> String {
    let t = raw.trim();
    let t = t.trim_end_matches(',');
    let t = t.trim();
    if t.len() >= 2
        && ((t.starts_with('\'') && t.ends_with('\''))
            || (t.starts_with('"') && t.ends_with('"')))
    {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn parse_num(raw: &str) -> Option<u32> {
    let t = raw.trim().trim_end_matches(',').trim();
    t.parse::<u32>().ok()
}

/// 解析 LOOT YAML 文本，返回 `小写插件名 -> 脏标志`。
pub fn parse_loot_dirty(text: &str) -> HashMap<String, DirtyInfo> {
    let mut out: HashMap<String, DirtyInfo> = HashMap::new();
    let mut current: Option<String> = None;
    let mut in_dirty = false;
    let mut dirty_indent = 0usize;
    let mut pending: Option<DirtyInfo> = None;

    let flush = |out: &mut HashMap<String, DirtyInfo>,
                 current: &Option<String>,
                 pending: &mut Option<DirtyInfo>| {
        if let (Some(name), Some(d)) = (current.as_ref(), pending.take()) {
            let e = out.entry(name.to_ascii_lowercase()).or_default();
            e.itm = e.itm.max(d.itm);
            e.udr = e.udr.max(d.udr);
            e.nav = e.nav.max(d.nav);
        }
    };

    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        // 顶层 plugins 之外的内容不处理（仅用当前插件名跟踪；遇到顶层键清空）。
        if indent == 0 && !trimmed.starts_with("plugins:") {
            flush(&mut out, &current, &mut pending);
            current = None;
            in_dirty = false;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            if indent <= 4 {
                flush(&mut out, &current, &mut pending);
                let name = unquote(rest);
                current = if name.is_empty() { None } else { Some(name) };
                in_dirty = false;
                dirty_indent = 0;
                continue;
            }
        }
        if current.is_none() {
            continue;
        }
        if trimmed == "dirty:" {
            flush(&mut out, &current, &mut pending);
            in_dirty = true;
            dirty_indent = indent;
            pending = Some(DirtyInfo::default());
            continue;
        }
        if in_dirty {
            // 离开 dirty 块（同级或更浅的新字段）。
            if indent <= dirty_indent {
                flush(&mut out, &current, &mut pending);
                in_dirty = false;
            } else if let Some((k, v)) = trimmed.split_once(':') {
                if let Some(p) = pending.as_mut() {
                    match k.trim() {
                        "itm" => {
                            if let Some(n) = parse_num(v) {
                                p.itm = p.itm.max(n);
                            }
                        }
                        "udr" => {
                            if let Some(n) = parse_num(v) {
                                p.udr = p.udr.max(n);
                            }
                        }
                        "nav" => {
                            if let Some(n) = parse_num(v) {
                                p.nav = p.nav.max(n);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    flush(&mut out, &current, &mut pending);
    out.retain(|_, d| d.any());
    out
}

/// 默认 LOOT 数据目录（LOOT 安装后写入的 `%LOCALAPPDATA%\LOOT\games\Skyrim Special Edition`）。
pub fn default_loot_data_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|p| PathBuf::from(p).join("AppData").join("Local"))
        })?;
    let dir = local.join("LOOT").join("games").join("Skyrim Special Edition");
    dir.is_dir().then_some(dir)
}

/// 当前生效的 LOOT 数据目录（`MOSSC_LOOT_DATA_DIR` 优先，否则本机默认目录）。
pub fn loot_data_dir() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("MOSSC_LOOT_DATA_DIR") {
        let dir = PathBuf::from(custom);
        if dir.is_dir() {
            return Some(dir);
        }
    }
    default_loot_data_dir()
}

/// 读取 masterlist.yaml（若有）与 userlist.yaml（若有）并合并脏标志。
pub fn load_dirty_flags() -> HashMap<String, DirtyInfo> {
    let mut map = HashMap::new();
    let Some(dir) = loot_data_dir() else {
        return map;
    };
    for file in ["masterlist.yaml", "userlist.yaml"] {
        let path = dir.join(file);
        if let Ok(text) = std::fs::read_to_string(&path) {
            merge_dirty(&mut map, parse_loot_dirty(&text));
        }
    }
    map
}

fn merge_dirty(dst: &mut HashMap<String, DirtyInfo>, src: HashMap<String, DirtyInfo>) {
    for (k, d) in src {
        let e = dst.entry(k).or_default();
        e.itm = e.itm.max(d.itm);
        e.udr = e.udr.max(d.udr);
        e.nav = e.nav.max(d.nav);
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dirty_entries_and_ignores_non_dirty_plugins() {
        let yaml = r#"
plugins:
  - name: 'Clean.esp'
    group: *mainGroup
  - name: 'Dawnguard.esm'
    tag:
      - C.Location
    dirty:
      # v1.5.97
      - <<: *quickClean
        crc: 0xCC81E5D8
        util: '[SSEEdit v4.0.4](https://example)'
        itm: 766
      - <<: *quickClean
        crc: 0x12345678
        itm: 700
        udr: 44
        nav: 2
    group: *dlcGroup
  - name: 'Update.esm'
    dirty:
      - crc: 0x1
        itm: 334
        udr: 92
        nav: 3
groups:
  - name: 'x'
"#;
        let map = parse_loot_dirty(yaml);
        assert!(!map.contains_key("clean.esp"));
        let d = map.get("dawnguard.esm").unwrap();
        assert_eq!((d.itm, d.udr, d.nav), (766, 44, 2));
        assert_eq!(d.summary(), "ITM 766 / UDR 44 / NAV 2");
        let u = map.get("update.esm").unwrap();
        assert_eq!((u.itm, u.udr, u.nav), (334, 92, 3));
    }
}