//! `plugins.txt`：`*` 表示启用；启停只切换已有行的 `*`，无损保留注释与行尾。
//!
//! 规则（主文档 3.2）：
//! - 不在 `plugins.txt` 的插件拒绝切换，并给出中文说明；
//! - 强制启用插件（本体 master / `Skyrim.ccc`）拒绝停用，并给出中文说明；
//! - 写盘由上层经 `AtomicStore` 完成（先 `.autosave` 再原子替换）。

use std::fmt;

use crate::text::{TextError, TextFile};

/// `plugins.txt` 中的一条插件行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginTxtEntry {
    /// 插件文件名（保留原始大小写）。
    pub name: String,
    /// 是否带 `*` 前缀。
    pub enabled: bool,
    /// 对应 [`TextFile`] 的行索引。
    line_index: usize,
}

/// 切换失败原因（中文说明可直接展示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginToggleError {
    /// 插件不在 `plugins.txt` 中。
    NotListed(String),
    /// 强制启用插件不可停用。
    Forced(String),
}

impl fmt::Display for PluginToggleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginToggleError::NotListed(n) => write!(
                f,
                "插件“{n}”不在 plugins.txt 中（未登记），无法切换启用状态"
            ),
            PluginToggleError::Forced(n) => write!(
                f,
                "插件“{n}”由游戏本体或官方内容强制启用，不能停用"
            ),
        }
    }
}

impl std::error::Error for PluginToggleError {}

/// 无损 `plugins.txt` 模型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginsTxt {
    text: TextFile,
    entries: Vec<PluginTxtEntry>,
}

impl PluginsTxt {
    /// 空文档。
    pub fn empty() -> Self {
        Self {
            text: TextFile::empty(),
            entries: Vec::new(),
        }
    }

    /// 从原始字节解析。
    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        Ok(Self::from_text_file(TextFile::parse(bytes)?))
    }

    /// 从 UTF-8 字符串解析。
    pub fn from_str(text: &str) -> Self {
        Self::from_text_file(TextFile::from_str(text))
    }

    /// 从无损文本模型构造。
    pub fn from_text_file(text: TextFile) -> Self {
        let entries = text
            .lines()
            .iter()
            .enumerate()
            .filter_map(|(i, l)| parse_line(i, &l.text))
            .collect();
        Self { text, entries }
    }

    
    /// 导出无损文本模型。
    pub fn to_text_file(&self) -> TextFile {
        self.text.clone()
    }

    /// 编码回字节（未修改时逐字节一致）。
    pub fn to_bytes(&self) -> Vec<u8> {
        self.text.to_bytes()
    }

    pub fn entries(&self) -> &[PluginTxtEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 查找插件（Windows 文件名不区分大小写），返回条目序号。
    pub fn position(&self, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.name.eq_ignore_ascii_case(name))
    }

    pub fn get(&self, name: &str) -> Option<&PluginTxtEntry> {
        self.position(name).and_then(|i| self.entries.get(i))
    }

    /// 某插件的启用状态；未登记返回 `None`。
    pub fn state_of(&self, name: &str) -> Option<bool> {
        self.get(name).map(|e| e.enabled)
    }

    /// 启用的插件数量。
    pub fn enabled_count(&self) -> usize {
        self.entries.iter().filter(|e| e.enabled).count()
    }

    /// 切换已有行的 `*` 前缀（不做强制插件检查；强制插件检查用 [`Self::set_enabled_checked`]）。
    /// 返回是否发生改变；未登记返回 [`PluginToggleError::NotListed`]。
    pub fn set_enabled(&mut self, name: &str, enabled: bool) -> Result<bool, PluginToggleError> {
        let idx = self
            .position(name)
            .ok_or_else(|| PluginToggleError::NotListed(name.to_owned()))?;
        if self.entries[idx].enabled == enabled {
            return Ok(false);
        }
        let entry = &mut self.entries[idx];
        let line_idx = entry.line_index;
        let raw = if enabled {
            format!("*{}", entry.name)
        } else {
            entry.name.clone()
        };
        entry.enabled = enabled;
        self.text.replace_line_text(line_idx, raw);
        Ok(true)
    }

    /// 带强制列表检查的切换：`forced` 中的插件拒绝任何状态变更（停用给出中文说明）。
    pub fn set_enabled_checked(
        &mut self,
        name: &str,
        enabled: bool,
        forced: &[String],
    ) -> Result<bool, PluginToggleError> {
        if forced.iter().any(|f| f.eq_ignore_ascii_case(name)) {
            return Err(PluginToggleError::Forced(name.to_owned()));
        }
        self.set_enabled(name, enabled)
    }

    /// 追加一行插件（用于安装/合并新插件；不写盘）。名称已存在（不区分大小写）返回 `false`。
    pub fn append_entry(&mut self, name: &str, enabled: bool) -> bool {
        if name.is_empty() || self.position(name).is_some() {
            return false;
        }
        let eol = self.text.default_ending();
        if let Some(last) = self.text.lines().last() {
            if last.ending.is_none() {
                self.text.ensure_final_newline(eol);
            }
        }
        let raw = if enabled {
            format!("*{name}")
        } else {
            name.to_owned()
        };
        self.text.push_line(raw, Some(eol));
        let line_index = self.text.line_count() - 1;
        self.entries.push(PluginTxtEntry {
            name: name.to_owned(),
            enabled,
            line_index,
        });
        true
    }

    /// 移除指定插件的整行登记（不区分大小写），保留其它行与注释；返回是否有变更。
    pub fn remove_entry(&mut self, name: &str) -> bool {
        let Some(idx) = self.position(name) else {
            return false;
        };
        let line_index = self.entries[idx].line_index;
        self.text.remove_line(line_index);
        *self = Self::from_text_file(self.text.clone());
        true
    }
}

fn parse_line(line_index: usize, raw: &str) -> Option<PluginTxtEntry> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (enabled, name) = if let Some(rest) = trimmed.strip_prefix('*') {
        (true, rest.trim())
    } else {
        (false, trimmed)
    };
    if name.is_empty() {
        return None;
    }
    Some(PluginTxtEntry {
        name: name.to_owned(),
        enabled,
        line_index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# This file was automatically generated by Mod Organizer.\r\n\
*unofficial skyrim special edition patch.esp\r\n\
*ATLM.esp\r\n\
Disabled.esp\r\n\
*ESPL Chinese Translation.esp\r\n";

    #[test]
    fn parse_entries_comments_ignored_and_byte_exact_roundtrip() {
        let doc = PluginsTxt::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(doc.len(), 4);
        assert_eq!(doc.enabled_count(), 3);
        assert_eq!(doc.state_of("ATLM.esp"), Some(true));
        assert_eq!(doc.state_of("Disabled.esp"), Some(false));
        assert_eq!(doc.state_of("missing.esp"), None);
        assert_eq!(doc.get("atlm.esp").unwrap().name, "ATLM.esp");
        let raw = String::from_utf8(doc.to_bytes()).unwrap();
        assert_eq!(raw, SAMPLE);
        assert!(raw.starts_with("# This file was automatically generated by Mod Organizer.\r\n"));
    }

    #[test]
    fn toggle_on_adds_star_and_off_removes_star() {
        let mut doc = PluginsTxt::from_str(SAMPLE);
        assert!(doc.set_enabled("Disabled.esp", true).unwrap());
        assert!(String::from_utf8(doc.to_bytes()).unwrap().contains("\r\n*Disabled.esp\r\n"));
        assert!(doc.set_enabled("ATLM.esp", false).unwrap());
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert!(out.contains("\r\nATLM.esp\r\n"));
        assert!(!out.contains("*ATLM.esp"));
        assert_eq!(doc.enabled_count(), 3);
    }

    #[test]
    fn toggle_is_case_insensitive_but_preserves_original_case() {
        let mut doc = PluginsTxt::from_str(SAMPLE);
        assert!(doc.set_enabled("atlm.esp", false).unwrap());
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert!(out.contains("\r\nATLM.esp\r\n"));
        assert_eq!(doc.get("ATLM.esp").unwrap().name, "ATLM.esp");
    }

    #[test]
    fn toggle_same_state_is_noop() {
        let mut doc = PluginsTxt::from_str(SAMPLE);
        assert!(!doc.set_enabled("ATLM.esp", true).unwrap());
        assert!(!doc.set_enabled("Disabled.esp", false).unwrap());
        assert_eq!(String::from_utf8(doc.to_bytes()).unwrap(), SAMPLE);
    }

    #[test]
    fn unlisted_plugin_is_rejected_with_chinese_message() {
        let mut doc = PluginsTxt::from_str(SAMPLE);
        let err = doc.set_enabled("未登记.esp", true).unwrap_err();
        assert_eq!(err, PluginToggleError::NotListed("未登记.esp".to_owned()));
        let msg = err.to_string();
        assert!(msg.contains("不在 plugins.txt"));
        assert!(msg.contains("未登记.esp"));
        assert_eq!(String::from_utf8(doc.to_bytes()).unwrap(), SAMPLE);
    }

    #[test]
    fn forced_plugin_rejects_toggle_with_chinese_message() {
        let mut doc = PluginsTxt::from_str(SAMPLE);
        let forced = vec!["atlm.esp".to_owned()];
        let err = doc.set_enabled_checked("ATLM.esp", false, &forced).unwrap_err();
        assert_eq!(err, PluginToggleError::Forced("ATLM.esp".to_owned()));
        assert!(err.to_string().contains("强制启用"));
        // 强制插件即使请求“启用”也不允许走切换路径（状态由强制来源决定）
        assert!(doc.set_enabled_checked("ATLM.esp", true, &forced).is_err());
        assert_eq!(String::from_utf8(doc.to_bytes()).unwrap(), SAMPLE);
    }

    #[test]
    fn checked_toggle_of_non_forced_plugin_works() {
        let mut doc = PluginsTxt::from_str(SAMPLE);
        let forced = vec!["ATLM.esp".to_owned()];
        assert!(doc.set_enabled_checked("Disabled.esp", true, &forced).unwrap());
        assert!(doc.set_enabled_checked("Disabled.esp", false, &forced).unwrap());
    }

    #[test]
    fn append_entry_adds_star_or_plain_line_and_rejects_duplicates() {
        let mut doc = PluginsTxt::from_str("# hdr\r\n*A.esp");
        assert!(doc.append_entry("B.esp", true));
        assert!(!doc.append_entry("b.esp", false));
        assert!(!doc.append_entry("", true));
        assert!(doc.append_entry("C.esp", false));
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert_eq!(out, "# hdr\r\n*A.esp\r\n*B.esp\r\nC.esp\r\n");
        assert_eq!(doc.len(), 3);
        assert_eq!(doc.state_of("c.esp"), Some(false));
        // 追加后仍可切换
        assert!(doc.set_enabled("C.esp", true).unwrap());
        assert_eq!(doc.state_of("C.esp"), Some(true));
    }

    #[test]
    fn lf_line_endings_and_bom_are_preserved() {
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice(b"*A.esp\nB.esp\n");
        let mut doc = PluginsTxt::parse(&raw).unwrap();
        doc.set_enabled("B.esp", true).unwrap();
        let out = doc.to_bytes();
        assert_eq!(&out[..3], &[0xEF, 0xBB, 0xBF]);
        assert_eq!(&out[3..], b"*A.esp\n*B.esp\n");
    }

    #[test]
    fn blank_and_whitespace_lines_are_preserved_and_not_entries() {
        let raw = "\r\n  \r\n*A.esp\r\n\r\n# tail comment\r\n";
        let doc = PluginsTxt::from_str(raw);
        assert_eq!(doc.len(), 1);
        assert_eq!(doc.to_bytes(), raw.as_bytes());
    }

    #[test]
    fn disabled_plugin_without_star_keeps_crlf_after_enable_toggle_cycle() {
        let raw = "A.esp\r\n";
        let mut doc = PluginsTxt::from_str(raw);
        doc.set_enabled("A.esp", true).unwrap();
        assert_eq!(doc.to_bytes(), b"*A.esp\r\n");
        doc.set_enabled("A.esp", false).unwrap();
        assert_eq!(doc.to_bytes(), b"A.esp\r\n");
    }
}