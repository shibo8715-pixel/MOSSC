//! 插件清单合并与 `loadorder.txt`。
//!
//! 规则（主文档 3.2 / 4.1）：
//! - 强制加载：本体 5 master（`Skyrim.esm`、`Update.esm`、`Dawnguard.esm`、`HearthFires.esm`、`Dragonborn.esm`）；
//! - 强制启用：`Skyrim.ccc` 列出的官方内容（75 条，随游戏版本/用户环境变化）；
//! - 显式启用：`plugins.txt` 中带 `*` 的行（强制插件不计入显式启用）；
//! - 生效加载 = 强制加载 ∪ 强制启用 ∪ 显式启用；
//! - 运行时模组索引：非 light 插件按 `00`、`01`… 递增；带 ESL 标志的 light 插件按 `FE:000`、`FE:001`… 递增；
//! - `loadorder.txt`：保留注释头；拖拽重排只改对应行；拒绝移动本体强制 master。

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use crate::plugin_header::{HeaderError, PluginHeader};
use crate::plugins::{PluginToggleError, PluginsTxt};
use crate::text::{TextError, TextFile};

/// 本体强制加载的 5 个 master（顺序固定）。
pub const FORCED_LOAD_MASTERS: [&str; 5] = [
    "Skyrim.esm",
    "Update.esm",
    "Dawnguard.esm",
    "HearthFires.esm",
    "Dragonborn.esm",
];

/// 插件文件扩展名类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginExt {
    Esm,
    Esp,
    Esl,
}

impl PluginExt {
    /// 按文件名后缀识别（不区分大小写）。
    pub fn from_name(name: &str) -> Option<Self> {
        let dot = name.rfind('.')?;
        match name[dot + 1..].to_ascii_lowercase().as_str() {
            "esm" => Some(PluginExt::Esm),
            "esp" => Some(PluginExt::Esp),
            "esl" => Some(PluginExt::Esl),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PluginExt::Esm => "esm",
            PluginExt::Esp => "esp",
            PluginExt::Esl => "esl",
        }
    }
}

/// 是否为本体 5 强制 master（不区分大小写）。
pub fn is_forced_load_master(name: &str) -> bool {
    FORCED_LOAD_MASTERS
        .iter()
        .any(|m| m.eq_ignore_ascii_case(name))
}

/// 强制启用插件名称列表：本体 5 master + `Skyrim.ccc` 条目（去重，不区分大小写）。
pub fn forced_plugin_names(ccc: &[String]) -> Vec<String> {
    let mut out: Vec<String> = FORCED_LOAD_MASTERS.iter().map(|s| (*s).to_owned()).collect();
    for name in ccc {
        if !name.is_empty() && !out.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            out.push(name.clone());
        }
    }
    out
}

/// 解析 `Skyrim.ccc` 文本：逐行去空白，跳过空行与 `#` 注释，去重（不区分大小写）。
pub fn parse_skyrim_ccc(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let t = line.trim().trim_start_matches('\u{FEFF}');
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if !out.iter().any(|n| n.eq_ignore_ascii_case(t)) {
            out.push(t.to_owned());
        }
    }
    out
}

/// 扫描若干目录的**顶层**插件文件（不递归、不跟随符号链接）。
/// `dirs_low_to_high` 按优先级从低到高；后面的目录覆盖前面的同名插件（不区分大小写）。
/// 返回 `小写文件名片` → `文件路径`。
pub fn discover_plugin_files(dirs_low_to_high: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let mut map: BTreeMap<String, PathBuf> = BTreeMap::new();
    for dir in dirs_low_to_high {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            if !ft.is_file() {
                continue;
            }
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(|s| s.to_owned()) else {
                continue;
            };
            if PluginExt::from_name(&name).is_some() {
                map.insert(name.to_ascii_lowercase(), path);
            }
        }
    }
    map
}

/// 单个插件的合并信息。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginEntry {
    /// 显示名（保留原始大小写）。
    pub name: String,
    /// 扩展名类别（无法识别为 `None`）。
    pub ext: Option<PluginExt>,
    /// 解析到的磁盘文件（未找到为 `None`）。
    pub path: Option<PathBuf>,
    /// 解析成功的插件头。
    pub header: Option<PluginHeader>,
    /// 插件头解析错误信息。
    pub header_error: Option<String>,
    /// 本体 5 强制 master。
    pub forced_load: bool,
    /// `Skyrim.ccc` 强制启用（不含本体 master）。
    pub forced_enabled: bool,
    /// 显式列在 `plugins.txt` 中。
    pub explicit_listed: bool,
    /// `plugins.txt` 中显式启用且不是强制插件。
    pub explicit_active: bool,
    /// 生效加载：强制加载 ∪ 强制启用 ∪ 显式启用。
    pub effective_active: bool,
    /// 生效/强制/登记了但磁盘上没有文件。
    pub missing_file: bool,
    /// 缺失的 master 列表（仅统计生效插件）。
    pub missing_masters: Vec<String>,
    /// ESL/ESM 头标志：master。
    pub is_master: bool,
    /// ESL/ESM 头标志：light。
    pub is_light: bool,
    /// `.esp` 但带 ESL 标志（ESPFE）。
    pub is_espfe: bool,
    /// 运行时模组索引（`00` / `FE:000`），未生效为 `None`。
    pub runtime_index: Option<String>,
}

/// 插件清单统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PluginListStats {
    pub total: usize,
    pub explicit_active: usize,
    pub forced_load: usize,
    pub forced_enabled: usize,
    pub disabled: usize,
    pub effective_active: usize,
    pub esm: usize,
    pub esp: usize,
    pub esl: usize,
    pub espfe: usize,
    pub header_errors: usize,
    pub missing_files: usize,
    pub missing_masters: usize,
}

/// 合并后的插件清单。
#[derive(Debug, Clone, PartialEq)]
pub struct PluginList {
    pub entries: Vec<PluginEntry>,
    pub stats: PluginListStats,
}

#[derive(Debug, Clone)]
struct UniverseItem {
    name: String,
    listed: bool,
    listed_enabled: bool,
    in_ccc: bool,
    forced_load: bool,
}

impl PluginList {
    /// 从磁盘读取插件头并构建清单。
    pub fn build(
        discovered: &BTreeMap<String, PathBuf>,
        plugins_txt: &PluginsTxt,
        ccc: &[String],
        load_order: &[String],
    ) -> Self {
        Self::build_with(discovered, plugins_txt, ccc, load_order, |p| {
            PluginHeader::parse_file(p)
        })
    }

    /// 可注入插件头读取器的构建入口（测试用）。
    pub fn build_with(
        discovered: &BTreeMap<String, PathBuf>,
        plugins_txt: &PluginsTxt,
        ccc: &[String],
        load_order: &[String],
        mut read_header: impl FnMut(&Path) -> Result<PluginHeader, HeaderError>,
    ) -> Self {
        let mut universe: BTreeMap<String, UniverseItem> = BTreeMap::new();

        // 1) 本体 5 强制 master
        for m in FORCED_LOAD_MASTERS {
            universe.insert(
                m.to_ascii_lowercase(),
                UniverseItem {
                    name: m.to_owned(),
                    listed: false,
                    listed_enabled: false,
                    in_ccc: false,
                    forced_load: true,
                },
            );
        }
        // 2) Skyrim.ccc 强制启用
        for name in ccc {
            if name.is_empty() {
                continue;
            }
            let key = name.to_ascii_lowercase();
            let item = universe.entry(key).or_insert_with(|| UniverseItem {
                name: name.clone(),
                listed: false,
                listed_enabled: false,
                in_ccc: false,
                forced_load: false,
            });
            item.in_ccc = true;
        }
        // 3) plugins.txt 显式登记
        for e in plugins_txt.entries() {
            let key = e.name.to_ascii_lowercase();
            let item = universe.entry(key).or_insert_with(|| UniverseItem {
                name: e.name.clone(),
                listed: false,
                listed_enabled: false,
                in_ccc: false,
                forced_load: false,
            });
            if !item.listed {
                item.listed = true;
                item.listed_enabled = e.enabled;
            }
        }
        // 4) 磁盘上发现的插件文件
        for (key, path) in discovered {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_owned())
                .unwrap_or_else(|| key.clone());
            universe.entry(key.clone()).or_insert_with(|| UniverseItem {
                name: file_name,
                listed: false,
                listed_enabled: false,
                in_ccc: false,
                forced_load: false,
            });
        }

        // 顺序：本体 5 master → loadorder.txt → plugins.txt → Skyrim.ccc → 其余按名称
        let mut order: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let push_key = |key: String, order: &mut Vec<String>, seen: &mut HashSet<String>| {
            if universe.contains_key(&key) && seen.insert(key.clone()) {
                order.push(key);
            }
        };
        for m in FORCED_LOAD_MASTERS {
            push_key(m.to_ascii_lowercase(), &mut order, &mut seen);
        }
        for name in load_order {
            push_key(name.to_ascii_lowercase(), &mut order, &mut seen);
        }
        for e in plugins_txt.entries() {
            push_key(e.name.to_ascii_lowercase(), &mut order, &mut seen);
        }
        for name in ccc {
            push_key(name.to_ascii_lowercase(), &mut order, &mut seen);
        }
        for key in universe.keys() {
            push_key(key.clone(), &mut order, &mut seen);
        }

        // 构建条目
        let mut entries: Vec<PluginEntry> = Vec::with_capacity(order.len());
        for key in order {
            let item = &universe[&key];
            let path = discovered.get(&key).cloned();
            let mut header: Option<PluginHeader> = None;
            let mut header_error: Option<String> = None;
            if let Some(p) = &path {
                match read_header(p) {
                    Ok(h) => header = Some(h),
                    Err(e) => header_error = Some(e.to_string()),
                }
            }
            let ext = PluginExt::from_name(&item.name);
            let forced_load = item.forced_load;
            let forced_enabled = item.in_ccc && !forced_load;
            let explicit_listed = item.listed;
            let explicit_active = item.listed && item.listed_enabled && !forced_load && !forced_enabled;
            let effective_active = forced_load || forced_enabled || explicit_active;
            let (is_master, is_light) = match (&header, ext) {
                (Some(h), _) => (h.is_master(), h.is_light()),
                (None, Some(PluginExt::Esm)) => (true, false),
                (None, Some(PluginExt::Esl)) => (false, true),
                _ => (false, false),
            };
            let is_espfe = ext == Some(PluginExt::Esp) && is_light;
            entries.push(PluginEntry {
                name: item.name.clone(),
                ext,
                path: path.clone(),
                header,
                header_error,
                forced_load,
                forced_enabled,
                explicit_listed,
                explicit_active,
                effective_active,
                missing_file: path.is_none(),
                missing_masters: Vec::new(),
                is_master,
                is_light,
                is_espfe,
                runtime_index: None,
            });
        }

        // 缺失 master 检查（只对生效插件；master 是否生效不区分大小写）
        let effective_keys: HashSet<String> = entries
            .iter()
            .filter(|e| e.effective_active)
            .map(|e| e.name.to_ascii_lowercase())
            .collect();
        for e in entries.iter_mut() {
            if !e.effective_active {
                continue;
            }
            if let Some(h) = &e.header {
                e.missing_masters = h
                    .masters
                    .iter()
                    .filter(|m| !effective_keys.contains(&m.to_ascii_lowercase()))
                    .cloned()
                    .collect();
            }
        }

        // 运行时模组索引
        let mut regular: u32 = 0;
        let mut light: u32 = 0;
        for e in entries.iter_mut() {
            if !e.effective_active {
                continue;
            }
            if e.is_light {
                if light <= 0xFFF {
                    e.runtime_index = Some(format!("FE:{light:03X}"));
                }
                light = light.saturating_add(1);
            } else {
                if regular <= 0xFF {
                    e.runtime_index = Some(format!("{regular:02X}"));
                }
                regular = regular.saturating_add(1);
            }
        }

        // 统计
        let mut stats = PluginListStats {
            total: entries.len(),
            ..Default::default()
        };
        for e in &entries {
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

        Self { entries, stats }
    }

    pub fn get(&self, name: &str) -> Option<&PluginEntry> {
        self.entries
            .iter()
            .find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// 生效插件的运行时索引（`00` / `FE:000`）。
    pub fn runtime_index_of(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(|e| e.runtime_index.as_deref())
    }
}

/// 切换插件启用状态（带强制插件检查：本体 5 master + `Skyrim.ccc`）。
pub fn toggle_plugin(
    plugins_txt: &mut PluginsTxt,
    name: &str,
    enabled: bool,
    ccc: &[String],
) -> Result<bool, PluginToggleError> {
    let forced = forced_plugin_names(ccc);
    plugins_txt.set_enabled_checked(name, enabled, &forced)
}

/// `loadorder.txt` 编辑错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOrderError {
    NotFound(String),
    LockedMaster(String),
    InvalidOrder(String),
}

impl fmt::Display for LoadOrderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadOrderError::NotFound(n) => write!(f, "loadorder.txt 中找不到插件“{n}”"),
            LoadOrderError::LockedMaster(n) => {
                write!(f, "“{n}”是游戏本体强制 master，不能在加载顺序中移动")
            }
            LoadOrderError::InvalidOrder(n) => write!(f, "loadorder.txt 排序结果无效：{n}"),
        }
    }
}

impl std::error::Error for LoadOrderError {}

/// 无损 `loadorder.txt` 模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOrder {
    text: TextFile,
    /// (行索引, 插件名)，按文件顺序。
    entries: Vec<(usize, String)>,
}

impl LoadOrder {
    pub fn empty() -> Self {
        Self {
            text: TextFile::empty(),
            entries: Vec::new(),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        Ok(Self::from_text_file(TextFile::parse(bytes)?))
    }

    pub fn from_str(text: &str) -> Self {
        Self::from_text_file(TextFile::from_str(text))
    }

    pub fn from_text_file(text: TextFile) -> Self {
        let entries = text
            .lines()
            .iter()
            .enumerate()
            .filter_map(|(i, l)| {
                let t = l.text.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with(';') {
                    None
                } else {
                    Some((i, t.to_owned()))
                }
            })
            .collect();
        Self { text, entries }
    }

    pub fn to_text_file(&self) -> TextFile {
        self.text.clone()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.text.to_bytes()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 按加载顺序列出插件名。
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|(_, n)| n.as_str()).collect()
    }

    /// 查找插件序号（不区分大小写）。
    pub fn position(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|(_, n)| n.eq_ignore_ascii_case(name))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.position(name).is_some()
    }

    /// 移除指定插件的加载顺序行（不区分大小写；本体强制 master 拒绝移除）。
    pub fn remove_plugin(&mut self, name: &str) -> bool {
        if is_forced_load_master(name) {
            return false;
        }
        let Some(pos) = self.position(name) else {
            return false;
        };
        let line_index = self.entries[pos].0;
        self.text.remove_line(line_index);
        *self = Self::from_text_file(self.text.clone());
        true
    }

    /// 前导连续锁定 master 的数量（可移动区从该序号开始）。
    fn leading_locked_count(&self) -> usize {
        self.entries
            .iter()
            .take_while(|(_, n)| is_forced_load_master(n))
            .count()
    }

    /// 把插件移动到目标序号 `to`（0 基，条目序号，不是文件行号）：
    /// - 本体 5 强制 master 拒绝移动；
    /// - 目标被钳制在可移动区（前导锁定 master 之后）；只改写条目所在行，注释头保留。
    pub fn move_plugin(&mut self, name: &str, to: usize) -> Result<usize, LoadOrderError> {
        let from = self
            .position(name)
            .ok_or_else(|| LoadOrderError::NotFound(name.to_owned()))?;
        if is_forced_load_master(name) {
            return Err(LoadOrderError::LockedMaster(name.to_owned()));
        }
        if self.entries.is_empty() {
            return Ok(from);
        }
        let first_movable = self.leading_locked_count();
        let mut target = to.min(self.entries.len() - 1);
        if target < first_movable {
            target = first_movable;
        }
        if target == from {
            return Ok(from);
        }
        let mut names: Vec<String> = self.entries.iter().map(|(_, n)| n.clone()).collect();
        let moved = names.remove(from);
        names.insert(target, moved);
        for (slot, new_name) in self.entries.iter().zip(names.iter()) {
            self.text.replace_line_text(slot.0, new_name.clone());
        }
        for (slot, new_name) in self.entries.iter_mut().zip(names.into_iter()) {
            slot.1 = new_name;
        }
        Ok(target)
    }

    /// 按给定名称顺序重排现有条目（集合必须完全一致，忽略大小写；注释头与原显示大小写保留）。
    /// 前导本体强制 master 允许保持原位，若被挪动则返回 `LockedMaster`。返回位置发生变化的条目数。
    pub fn reorder(&mut self, ordered: &[String]) -> Result<usize, LoadOrderError> {
        if ordered.len() != self.entries.len() {
            return Err(LoadOrderError::InvalidOrder(format!(
                "需要 {} 项，实际 {} 项",
                self.entries.len(),
                ordered.len()
            )));
        }
        let mut old_keys: Vec<String> = self
            .entries
            .iter()
            .map(|(_, n)| n.to_ascii_lowercase())
            .collect();
        let mut new_keys: Vec<String> = ordered.iter().map(|n| n.to_ascii_lowercase()).collect();
        old_keys.sort();
        new_keys.sort();
        if old_keys != new_keys {
            return Err(LoadOrderError::InvalidOrder(
                "排序集合与 loadorder.txt 现有条目不一致".into(),
            ));
        }
        let locked = self.leading_locked_count();
        for (i, slot) in self.entries.iter().take(locked).enumerate() {
            if !slot.1.eq_ignore_ascii_case(&ordered[i]) {
                return Err(LoadOrderError::LockedMaster(slot.1.clone()));
            }
        }
        let display: Vec<String> = ordered
            .iter()
            .map(|name| {
                self.entries
                    .iter()
                    .find(|(_, n)| n.eq_ignore_ascii_case(name))
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| name.clone())
            })
            .collect();
        let changed = self
            .entries
            .iter()
            .zip(display.iter())
            .filter(|((_, old), new)| !old.eq_ignore_ascii_case(new))
            .count();
        if changed == 0 {
            return Ok(0);
        }
        for (slot, new_name) in self.entries.iter().zip(display.iter()) {
            self.text.replace_line_text(slot.0, new_name.clone());
        }
        for (slot, new_name) in self.entries.iter_mut().zip(display.into_iter()) {
            slot.1 = new_name;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_header::{FLAG_LIGHT, FLAG_MASTER};
    use crate::test_support::TempDir;

    fn sub(sig: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(sig);
        v.extend_from_slice(&(body.len() as u16).to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    fn record(flags: u32, masters: &[&str]) -> Vec<u8> {
        let mut payload = Vec::new();
        let mut hedr = Vec::new();
        hedr.extend_from_slice(&1.71f32.to_le_bytes());
        hedr.extend_from_slice(&1u32.to_le_bytes());
        hedr.extend_from_slice(&0u32.to_le_bytes());
        payload.extend(sub(b"HEDR", &hedr));
        for m in masters {
            let mut body = m.as_bytes().to_vec();
            body.push(0);
            payload.extend(sub(b"MAST", &body));
        }
        let mut v = Vec::new();
        v.extend_from_slice(b"TES4");
        v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        v.extend_from_slice(&flags.to_le_bytes());
        v.extend_from_slice(&[0u8; 12]);
        v.extend_from_slice(&payload);
        v
    }

    fn write_plugin(dir: &Path, name: &str, flags: u32, masters: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), record(flags, masters)).unwrap();
    }

    fn ccc_sample() -> Vec<String> {
        vec![
            "ccModA.esl".to_owned(),
            "ccModB.esm".to_owned(),
            "ccModA.esl".to_owned(),
        ]
    }

    #[test]
    fn ext_detection_is_case_insensitive() {
        assert_eq!(PluginExt::from_name("A.ESM"), Some(PluginExt::Esm));
        assert_eq!(PluginExt::from_name("b.esp"), Some(PluginExt::Esp));
        assert_eq!(PluginExt::from_name("c.EsL"), Some(PluginExt::Esl));
        assert_eq!(PluginExt::from_name("meta.ini"), None);
        assert_eq!(PluginExt::from_name("noext"), None);
        assert_eq!(PluginExt::Esm.as_str(), "esm");
    }

    #[test]
    fn parse_ccc_skips_blank_comments_and_dedupes() {
        let text = "# comment\r\nccA.esl\r\n\r\n  ccB.esm  \r\nCCA.ESL\r\n";
        assert_eq!(parse_skyrim_ccc(text), vec!["ccA.esl".to_owned(), "ccB.esm".to_owned()]);
    }

    #[test]
    fn forced_names_include_base_masters_plus_ccc_without_duplicates() {
        let names = forced_plugin_names(&ccc_sample());
        assert_eq!(names.len(), 5 + 2);
        assert_eq!(&names[..5], &FORCED_LOAD_MASTERS);
        assert!(names.contains(&"ccModA.esl".to_owned()));
        assert!(is_forced_load_master("skyrim.esm"));
        assert!(!is_forced_load_master("Mod.esp"));
    }

    #[test]
    fn discover_scans_only_top_level_real_files_and_higher_dir_overrides() {
        let dir = TempDir::new("discover");
        let low = dir.path().join("low");
        let high = dir.path().join("high");
        write_plugin(&low, "Same.esp", 0, &[]);
        write_plugin(&low, "LowOnly.esm", FLAG_MASTER, &[]);
        write_plugin(&high, "same.ESP", 0, &[]);
        std::fs::create_dir_all(low.join("sub")).unwrap();
        std::fs::write(low.join("sub").join("Nested.esp"), b"x").unwrap();
        std::fs::write(low.join("meta.ini"), b"[General]").unwrap();
        std::fs::write(low.join("readme.txt"), b"x").unwrap();
        let map = discover_plugin_files(&[low.clone(), high.clone(), dir.path().join("missing")]);
        let keys: Vec<&str> = map.keys().map(|s| s.as_str()).collect();
        assert_eq!(keys, vec!["lowonly.esm", "same.esp"]);
        assert!(map["same.esp"].starts_with(&high));
        assert!(map["lowonly.esm"].starts_with(&low));
    }

    #[test]
    fn build_merges_forced_explicit_and_discovered_plugins() {
        let dir = TempDir::new("plist-basic");
        let mods = dir.path().join("mods");
        write_plugin(&mods, "Skyrim.esm", FLAG_MASTER, &[]);
        write_plugin(&mods, "Update.esm", FLAG_MASTER, &["Skyrim.esm"]);
        write_plugin(&mods, "Dawnguard.esm", FLAG_MASTER, &["Skyrim.esm", "Update.esm"]);
        write_plugin(&mods, "HearthFires.esm", FLAG_MASTER, &["Skyrim.esm", "Update.esm"]);
        write_plugin(&mods, "Dragonborn.esm", FLAG_MASTER, &["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm"]);
        write_plugin(&mods, "ccModA.esl", FLAG_LIGHT, &["Skyrim.esm"]);
        write_plugin(&mods, "Active.esp", 0, &["Skyrim.esm"]);
        write_plugin(&mods, "Off.esp", 0, &["Skyrim.esm"]);
        write_plugin(&mods, "Unlisted.esp", 0, &[]);
        let discovered = discover_plugin_files(&[mods]);
        let plugins_txt = PluginsTxt::from_str("# hdr\r\n*Active.esp\r\nOff.esp\r\n");
        let ccc = vec!["ccModA.esl".to_owned(), "ccModB.esm".to_owned()];
        let list = PluginList::build(&discovered, &plugins_txt, &ccc, &[]);

        let s = list.stats;
        assert_eq!(s.forced_load, 5);
        assert_eq!(s.forced_enabled, 2); // ccModA + ccModB(缺失文件)
        assert_eq!(s.explicit_active, 1);
        assert_eq!(s.disabled, 1);
        assert_eq!(s.effective_active, 8); // 5 + 2 + 1
        assert_eq!(s.missing_files, 1); // ccModB.esm
        assert_eq!(s.esm, 6); // 5 base + ccModB(缺失文件，按扩展名计 ESM)
        assert_eq!(s.esp, 3); // Active, Off, Unlisted
        assert_eq!(s.esl, 1);

        let active = list.get("Active.esp").unwrap();
        assert!(active.effective_active && active.explicit_active && !active.forced_load);
        assert!(active.missing_masters.is_empty());
        let off = list.get("Off.esp").unwrap();
        assert!(!off.effective_active && off.explicit_listed && !off.explicit_active);
        let cc = list.get("ccModA.esl").unwrap();
        assert!(cc.forced_enabled && cc.effective_active && cc.is_light);
        let missing = list.get("ccModB.esm").unwrap();
        assert!(missing.missing_file && missing.forced_enabled && missing.effective_active);
    }

    #[test]
    fn runtime_indices_regular_hex_and_light_fe_hex() {
        let dir = TempDir::new("plist-index");
        let mods = dir.path().join("mods");
        write_plugin(&mods, "Skyrim.esm", FLAG_MASTER, &[]);
        write_plugin(&mods, "Update.esm", FLAG_MASTER, &["Skyrim.esm"]);
        write_plugin(&mods, "LightA.esl", FLAG_LIGHT, &["Skyrim.esm"]);
        write_plugin(&mods, "Espfe.esp", FLAG_LIGHT, &["Skyrim.esm"]);
        write_plugin(&mods, "Regular.esp", 0, &["Skyrim.esm"]);
        let discovered = discover_plugin_files(&[mods]);
        let plugins_txt = PluginsTxt::from_str("*Regular.esp\r\n");
        let ccc = vec!["LightA.esl".to_owned(), "Espfe.esp".to_owned()];
        let list = PluginList::build(&discovered, &plugins_txt, &ccc, &[]);
        assert_eq!(list.runtime_index_of("Skyrim.esm"), Some("00"));
        assert_eq!(list.runtime_index_of("Update.esm"), Some("01"));
        // 其余 3 个本体强制 master 也占非 light 索引（02..04），Regular.esp 排在其后
        assert_eq!(list.runtime_index_of("Dawnguard.esm"), Some("02"));
        assert_eq!(list.runtime_index_of("Regular.esp"), Some("05"));
        assert_eq!(list.runtime_index_of("LightA.esl"), Some("FE:000"));
        assert_eq!(list.runtime_index_of("Espfe.esp"), Some("FE:001"));
        let espfe = list.get("Espfe.esp").unwrap();
        assert!(espfe.is_espfe && espfe.is_light && espfe.ext == Some(PluginExt::Esp));
        let s = list.stats;
        assert_eq!(s.espfe, 1);
        assert_eq!(s.esm, 5); // 5 个本体强制 master 始终入列（其中 3 个在测试里缺文件）
        assert_eq!(s.esp, 2);
        assert_eq!(s.esl, 1);
        assert_eq!(s.missing_files, 3);
    }

    #[test]
    fn disabled_plugin_gets_no_runtime_index() {
        let dir = TempDir::new("plist-disabled");
        let mods = dir.path().join("mods");
        write_plugin(&mods, "Off.esp", 0, &[]);
        let discovered = discover_plugin_files(&[mods]);
        let plugins_txt = PluginsTxt::from_str("Off.esp\r\n");
        let list = PluginList::build(&discovered, &plugins_txt, &[], &[]);
        assert!(list.get("Off.esp").unwrap().runtime_index.is_none());
        assert_eq!(list.stats.effective_active, 5);
    }

    #[test]
    fn missing_masters_detected_case_insensitively() {
        let dir = TempDir::new("plist-missing-masters");
        let mods = dir.path().join("mods");
        write_plugin(&mods, "Needs.esm", 0, &["skyrim.esm", "Some Absent.esm"]);
        let discovered = discover_plugin_files(&[mods]);
        let plugins_txt = PluginsTxt::from_str("*Needs.esm\r\n");
        let list = PluginList::build(&discovered, &plugins_txt, &[], &[]);
        let e = list.get("Needs.esm").unwrap();
        assert_eq!(e.missing_masters, vec!["Some Absent.esm".to_owned()]);
        assert_eq!(list.stats.missing_masters, 1);
    }

    #[test]
    fn header_errors_are_recorded_without_panicking() {
        let dir = TempDir::new("plist-header-err");
        let mods = dir.path().join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("Broken.esp"), b"not a plugin").unwrap();
        let discovered = discover_plugin_files(&[mods]);
        let plugins_txt = PluginsTxt::from_str("*Broken.esp\r\n");
        let list = PluginList::build(&discovered, &plugins_txt, &[], &[]);
        let e = list.get("Broken.esp").unwrap();
        assert!(e.header.is_none());
        assert!(e.header_error.as_deref().unwrap().contains("过短"));
        assert_eq!(list.stats.header_errors, 1);
    }

    #[test]
    fn load_order_defines_final_entry_order() {
        let dir = TempDir::new("plist-order");
        let mods = dir.path().join("mods");
        write_plugin(&mods, "Skyrim.esm", FLAG_MASTER, &[]);
        write_plugin(&mods, "A.esp", 0, &[]);
        write_plugin(&mods, "B.esp", 0, &[]);
        let discovered = discover_plugin_files(&[mods]);
        let plugins_txt = PluginsTxt::from_str("*A.esp\r\n*B.esp\r\n");
        let load_order = vec!["B.esp".to_owned(), "A.esp".to_owned()];
        let list = PluginList::build(&discovered, &plugins_txt, &[], &load_order);
        let names: Vec<&str> = list.entries.iter().map(|e| e.name.as_str()).collect();
        // 本体 master 固定在最前，随后按 loadorder.txt
        assert_eq!(&names[..6], &["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm", "B.esp"]);
        assert_eq!(names[6], "A.esp");
    }

    #[test]
    fn toggle_plugin_respects_base_masters_and_ccc() {
        let mut doc = PluginsTxt::from_str("*Skyrim.esm\r\n*ccModA.esl\r\n*Normal.esp\r\n");
        let ccc = vec!["ccModA.esl".to_owned()];
        assert!(matches!(
            toggle_plugin(&mut doc, "ccModA.esl", false, &ccc),
            Err(PluginToggleError::Forced(_))
        ));
        assert!(matches!(
            toggle_plugin(&mut doc, "Skyrim.esm", false, &ccc),
            Err(PluginToggleError::Forced(_))
        ));
        assert!(toggle_plugin(&mut doc, "Normal.esp", false, &ccc).unwrap());
        assert!(matches!(
            toggle_plugin(&mut doc, "NotListed.esp", true, &ccc),
            Err(PluginToggleError::NotListed(_))
        ));
    }

    #[test]
    fn load_order_parse_preserves_header_and_roundtrips() {
        let raw = "# This file was automatically generated by Mod Organizer.\r\nSkyrim.esm\r\nA.esp\r\n\r\n# note\r\nB.esp\r\n";
        let lo = LoadOrder::parse(raw.as_bytes()).unwrap();
        assert_eq!(lo.names(), vec!["Skyrim.esm", "A.esp", "B.esp"]);
        assert_eq!(lo.len(), 3);
        assert!(lo.contains("b.esp"));
        assert_eq!(lo.position("B.esp"), Some(2));
        assert_eq!(String::from_utf8(lo.to_bytes()).unwrap(), raw);
    }

    #[test]
    fn load_order_move_plugin_rewrites_only_entry_lines() {
        let raw = "# header\r\nSkyrim.esm\r\nUpdate.esm\r\nA.esp\r\n# comment\r\nB.esp\r\nC.esp\r\n";
        let mut lo = LoadOrder::from_str(raw);
        // B.esp（序号 3）移到可移动区最前（序号 2，紧随锁定 master 之后）
        let new_pos = lo.move_plugin("B.esp", 0).unwrap();
        assert_eq!(new_pos, 2);
        assert_eq!(lo.names(), vec!["Skyrim.esm", "Update.esm", "B.esp", "A.esp", "C.esp"]);
        let out = String::from_utf8(lo.to_bytes()).unwrap();
        assert_eq!(out, "# header\r\nSkyrim.esm\r\nUpdate.esm\r\nB.esp\r\n# comment\r\nA.esp\r\nC.esp\r\n");
        // 往后移到末尾
        let p = lo.move_plugin("B.esp", 99).unwrap();
        assert_eq!(p, 4);
        assert_eq!(lo.names(), vec!["Skyrim.esm", "Update.esm", "A.esp", "C.esp", "B.esp"]);
    }

    #[test]
    fn load_order_refuses_moving_base_masters_and_missing_plugin() {
        let mut lo = LoadOrder::from_str("Skyrim.esm\r\nUpdate.esm\r\nA.esp\r\n");
        let err = lo.move_plugin("Skyrim.esm", 2).unwrap_err();
        assert_eq!(err, LoadOrderError::LockedMaster("Skyrim.esm".to_owned()));
        assert!(err.to_string().contains("强制 master"));
        assert!(lo.move_plugin("Dawnguard.esm", 1).is_err());
        assert_eq!(lo.move_plugin("Nope.esp", 0), Err(LoadOrderError::NotFound("Nope.esp".to_owned())));
        assert_eq!(lo.names(), vec!["Skyrim.esm", "Update.esm", "A.esp"]);
    }

    #[test]
    fn load_order_move_to_same_position_is_noop() {
        let raw = "Skyrim.esm\r\nA.esp\r\nB.esp\r\n";
        let mut lo = LoadOrder::from_str(raw);
        assert_eq!(lo.move_plugin("A.esp", 1).unwrap(), 1);
        assert_eq!(String::from_utf8(lo.to_bytes()).unwrap(), raw);
    }

    #[test]
    fn load_order_reorder_preserves_comments_and_keeps_locked_masters() {
        let raw = "# header\r\nSkyrim.esm\r\nUpdate.esm\r\nB.esp\r\n# note\r\nA.esp\r\n";
        let mut lo = LoadOrder::from_str(raw);
        let ordered = vec![
            "Skyrim.esm".to_owned(),
            "Update.esm".to_owned(),
            "A.esp".to_owned(),
            "B.esp".to_owned(),
        ];
        assert_eq!(lo.reorder(&ordered).unwrap(), 2);
        assert_eq!(
            String::from_utf8(lo.to_bytes()).unwrap(),
            "# header\r\nSkyrim.esm\r\nUpdate.esm\r\nA.esp\r\n# note\r\nB.esp\r\n"
        );
        // 已经是有序时返回 0 且字节不变
        let bytes = lo.to_bytes();
        assert_eq!(lo.reorder(&ordered).unwrap(), 0);
        assert_eq!(lo.to_bytes(), bytes);
        // 不允许改动前导强制 master 位置
        let bad = vec![
            "Update.esm".to_owned(),
            "Skyrim.esm".to_owned(),
            "A.esp".to_owned(),
            "B.esp".to_owned(),
        ];
        assert_eq!(
            lo.reorder(&bad),
            Err(LoadOrderError::LockedMaster("Skyrim.esm".to_owned()))
        );
        // 集合或数量不一致直接拒绝
        assert!(matches!(
            lo.reorder(&["Skyrim.esm".to_owned(), "A.esp".to_owned()]),
            Err(LoadOrderError::InvalidOrder(_))
        ));
        assert!(matches!(
            lo.reorder(&[
                "Skyrim.esm".to_owned(),
                "Update.esm".to_owned(),
                "A.esp".to_owned(),
                "Nope.esp".to_owned()
            ]),
            Err(LoadOrderError::InvalidOrder(_))
        ));
    }
}