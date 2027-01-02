//! 模组 `meta.ini` 的无损读取与写回。
//!
//! 只对外暴露 `[General]` 中编辑 UI 需要的字段；编辑**主要只改 `version` 与 `notes`**，
//! 只重写被改动的行，其余键（`color=@Variant(...)`、`category`、`[installedFiles]`、注释、
//! 未知键等）逐字节保留。未修改的文档可逐字节往返。

use crate::ini::IniDoc;
use crate::text::{TextError, TextFile};

/// 允许通过编辑入口改写的字段。
pub const EDITABLE_META_KEYS: [&str; 2] = ["version", "notes"];

/// 安装与 N 网更新流程可写入的元数据字段。
pub const TRUSTED_META_KEYS: [&str; 5] = ["version", "notes", "modid", "url", "newestVersion"];

/// 从 `meta.ini` 读取的元数据（`[General]` 白名单字段，解码后的字符串）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModMeta {
    pub modid: Option<String>,
    pub version: Option<String>,
    /// N 网最新版本（版本查询后写入的 `newestVersion`，用于版本列比较）。
    pub newest_version: Option<String>,
    pub comments: Option<String>,
    pub notes: Option<String>,
    pub url: Option<String>,
    pub installation_file: Option<String>,
    pub repository: Option<String>,
    pub game_name: Option<String>,
    pub nexus_category: Option<String>,
    pub tracked: Option<String>,
    pub endorsed: Option<String>,
    pub category: Option<String>,
    /// 模组标注适配的游戏版本（`gameVersion`，为空表示未声明）。
    pub game_version: Option<String>,
    /// 模组要求的最低游戏版本（`minGameVersion`）。
    pub min_game_version: Option<String>,
    /// 模组允许的最高游戏版本（`maxGameVersion`）。
    pub max_game_version: Option<String>,
    /// 可选 ESP：被移到“可选”侧的插件文件名（小写不重复保存，原顺序保留）。
    pub optional_esps: Vec<String>,
}

/// `meta.ini` 的单次编辑请求：`None` 表示不改该字段。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MetaEdit {
    pub version: Option<String>,
    pub notes: Option<String>,
}

impl MetaEdit {
    pub fn new(version: Option<&str>, notes: Option<&str>) -> Self {
        Self {
            version: version.map(|s| s.to_owned()),
            notes: notes.map(|s| s.to_owned()),
        }
    }
}

/// 无损 `meta.ini` 文档。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaIni {
    doc: IniDoc,
}

const SECTION_GENERAL: &str = "General";

/// 解析 `optionalESPs` 值：兼容逗号、分号与换行分隔。
fn parse_optional_esps(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw.split([',', ';', '\n', '\r']) {
        let t = item.trim();
        if t.is_empty() {
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_owned());
        }
    }
    out
}

impl MetaIni {
    pub fn empty() -> Self {
        Self { doc: IniDoc::empty() }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        Ok(Self { doc: IniDoc::parse(bytes)? })
    }

    pub fn from_str(text: &str) -> Self {
        Self { doc: IniDoc::from_str(text) }
    }

    pub fn from_text_file(tf: TextFile) -> Self {
        // 经字节级往返重建 INI 文档，保持 BOM/行尾
        match IniDoc::parse(&tf.to_bytes()) {
            Ok(doc) => Self { doc },
            Err(_) => Self::empty(),
        }
    }

    pub fn to_text_file(&self) -> TextFile {
        self.doc.to_text_file()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.doc.to_bytes()
    }

    fn general_string(&self, key: &str) -> Option<String> {
        self.doc.get_value(SECTION_GENERAL, key).map(|v| v.as_string())
    }

    /// 读取 `[General]` 白名单字段。
    pub fn meta(&self) -> ModMeta {
        ModMeta {
            modid: self.general_string("modid"),
            version: self.general_string("version"),
            newest_version: self.general_string("newestVersion"),
            comments: self.general_string("comments"),
            notes: self.general_string("notes"),
            url: self.general_string("url"),
            installation_file: self.general_string("installationFile"),
            repository: self.general_string("repository"),
            game_name: self.general_string("gameName"),
            nexus_category: self.general_string("nexusCategory"),
            tracked: self.general_string("tracked"),
            endorsed: self.general_string("endorsed"),
            category: self.general_string("category"),
            game_version: self.general_string("gameVersion"),
            min_game_version: self.general_string("minGameVersion"),
            max_game_version: self.general_string("maxGameVersion"),
            optional_esps: self
                .general_string("optionalESPs")
                .map(|s| parse_optional_esps(&s))
                .unwrap_or_default(),
        }
    }

    /// 写入可选 ESP 列表（逗号分隔；为空时移除该键）；值未变化时不触碰文档。
    pub fn set_optional_esps(&mut self, list: &[String]) -> bool {
        let cleaned: Vec<String> = list
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        let new_value = cleaned.join(",");
        let old_value = self.general_string("optionalESPs").unwrap_or_default();
        if new_value == old_value {
            return false;
        }
        if cleaned.is_empty() {
            self.doc.remove_key(SECTION_GENERAL, "optionalESPs");
        } else {
            self.doc.set_string(SECTION_GENERAL, "optionalESPs", &new_value);
        }
        true
    }

    
    /// 写入一个 `[General]` 字段：值未变化时不触碰文档，返回 `false`；
    /// 变化时只重写该行（缺失则插入该节末尾/文件末尾），返回 `true`。
    /// 编辑入口只允许 [`EDITABLE_META_KEYS`] 中的键（`version`、`notes`）。
    pub fn set_editable(&mut self, key: &str, value: &str) -> Result<bool, MetaEditError> {
        if !EDITABLE_META_KEYS.contains(&key) {
            return Err(MetaEditError::NotEditable(key.to_owned()));
        }
        let existing = self.general_string(key);
        match &existing {
            Some(cur) if cur == value => return Ok(false),
            // 键不存在且写入空串：没有可清除的内容，不新增空行
            None if value.is_empty() => return Ok(false),
            _ => {}
        }
        self.doc.set_string(SECTION_GENERAL, key, value);
        Ok(true)
    }

    /// 供安装与 N 网更新流程写入受信任字段（空值移除该键）。
    pub fn set_trusted_general(&mut self, key: &str, value: Option<&str>) -> bool {
        if !TRUSTED_META_KEYS.contains(&key) {
            return false;
        }
        let cleaned = value.map(str::trim).filter(|s| !s.is_empty());
        let existing = self.general_string(key);
        match (existing.as_deref(), cleaned) {
            (None, None) => false,
            (Some(""), None) => {
                self.doc.remove_key(SECTION_GENERAL, key);
                true
            }
            (Some(cur), Some(new)) if cur == new => false,
            (_, Some(new)) => {
                self.doc.set_string(SECTION_GENERAL, key, new);
                true
            }
            (Some(_), None) => {
                self.doc.remove_key(SECTION_GENERAL, key);
                true
            }
        }
    }

    pub fn set_modid(&mut self, value: Option<&str>) -> bool {
        self.set_trusted_general("modid", value)
    }

    pub fn set_url(&mut self, value: Option<&str>) -> bool {
        self.set_trusted_general("url", value)
    }

    pub fn set_import_version(&mut self, value: Option<&str>) -> bool {
        self.set_trusted_general("version", value)
    }

    pub fn set_newest_version(&mut self, value: Option<&str>) -> bool {
        self.set_trusted_general("newestVersion", value)
    }

    /// 安装封装包后写入来源归档名（非用户编辑字段，不走 `EDITABLE_META_KEYS` 门禁）。
    pub fn set_installation_file(&mut self, value: &str) -> bool {
        if self.general_string("installationFile").as_deref() == Some(value) {
            return false;
        }
        self.doc.set_string(SECTION_GENERAL, "installationFile", value);
        true
    }

    pub fn set_version(&mut self, value: &str) -> Result<bool, MetaEditError> {
        self.set_editable("version", value)
    }

    pub fn set_notes(&mut self, value: &str) -> Result<bool, MetaEditError> {
        self.set_editable("notes", value)
    }

    /// 应用一次编辑请求；只重写被改且确有变化的字段。
    pub fn apply_edit(&mut self, edit: &MetaEdit) -> Result<bool, MetaEditError> {
        let mut changed = false;
        if let Some(v) = &edit.version {
            changed |= self.set_version(v)?;
        }
        if let Some(n) = &edit.notes {
            changed |= self.set_notes(n)?;
        }
        Ok(changed)
    }
}

/// `meta.ini` 编辑错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetaEditError {
    NotEditable(String),
}

impl std::fmt::Display for MetaEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MetaEditError::NotEditable(k) => write!(f, "字段“{k}”不允许在 meta.ini 中编辑"),
        }
    }
}

impl std::error::Error for MetaEditError {}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[General]\r\n\
category=\"-1,\"\r\n\
version=1.2.3\r\n\
newestVersion=2.0.0\r\n\
comments=作者留下的说明\r\n\
notes=第一行\r\n\
modid=123456\r\n\
repository=Nexus\r\n\
nexusCategory=42\r\n\
tracked=1\r\n\
color=@Variant(\\0\\0\\0\\x43\\0\\xff\\xff\\0\\0\\0\\0\\0\\0\\0\\0)\r\n\
installationFile=xxx.7z\r\n\
url=https://example.invalid/mod\r\n\
\r\n\
[installedFiles]\r\n\
size=0\r\n";

    #[test]
    fn meta_ini_roundtrips_byte_exact() {
        let m = MetaIni::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(m.to_bytes(), SAMPLE.as_bytes());
        let from_str = MetaIni::from_str(SAMPLE);
        assert_eq!(from_str.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn reads_general_whitelist_fields() {
        let m = MetaIni::from_str(SAMPLE);
        let meta = m.meta();
        assert_eq!(meta.modid.as_deref(), Some("123456"));
        assert_eq!(meta.version.as_deref(), Some("1.2.3"));
        assert_eq!(meta.newest_version.as_deref(), Some("2.0.0"));
        assert_eq!(meta.comments.as_deref(), Some("作者留下的说明"));
        assert_eq!(meta.notes.as_deref(), Some("第一行"));
        assert_eq!(meta.repository.as_deref(), Some("Nexus"));
        assert_eq!(meta.nexus_category.as_deref(), Some("42"));
        assert_eq!(meta.tracked.as_deref(), Some("1"));
        assert_eq!(meta.installation_file.as_deref(), Some("xxx.7z"));
        assert_eq!(meta.url.as_deref(), Some("https://example.invalid/mod"));
        assert_eq!(meta.category.as_deref(), Some("-1,"));
        assert_eq!(meta.endorsed, None);
        assert_eq!(meta.game_name, None);
    }

    #[test]
    fn set_version_rewrites_only_version_line() {
        let mut m = MetaIni::from_str(SAMPLE);
        assert!(m.set_version("2.0.0").unwrap());
        let out = String::from_utf8(m.to_bytes()).unwrap();
        assert!(out.contains("\r\nversion=2.0.0\r\n"));
        assert!(!out.contains("version=1.2.3"));
        assert!(out.contains("notes=第一行\r\n"));
        assert!(out.contains("color=@Variant(\\0\\0\\0\\x43\\0\\xff\\xff\\0\\0\\0\\0\\0\\0\\0\\0)\r\n"), "{out}");
        assert!(out.contains("[installedFiles]\r\nsize=0\r\n"));
        // 只改了一行：行数不变
        assert_eq!(out.lines().count(), SAMPLE.lines().count());
    }

    #[test]
    fn set_notes_with_special_chars_roundtrips() {
        let mut m = MetaIni::from_str(SAMPLE);
        let note = "需要 \"引号\"、分号; 等号= 和换行\n第二行";
        assert!(m.set_notes(note).unwrap());
        let bytes = m.to_bytes();
        let reparsed = MetaIni::parse(&bytes).unwrap();
        assert_eq!(reparsed.meta().notes.as_deref(), Some(note));
        // 其余字段保持不变
        assert_eq!(reparsed.meta().version.as_deref(), Some("1.2.3"));
        assert_eq!(reparsed.meta().modid.as_deref(), Some("123456"));
        let out = String::from_utf8(bytes).unwrap();
        assert!(out.contains("color=@Variant(\\0\\0\\0\\x43"), "{out}");
    }

    #[test]
    fn unchanged_value_is_noop_and_keeps_bytes() {
        let mut m = MetaIni::from_str(SAMPLE);
        assert!(!m.set_version("1.2.3").unwrap());
        assert!(!m.set_notes("第一行").unwrap());
        assert!(!m.apply_edit(&MetaEdit::new(Some("1.2.3"), Some("第一行"))).unwrap());
        assert_eq!(m.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn apply_edit_only_touches_requested_changed_fields() {
        let mut m = MetaIni::from_str(SAMPLE);
        let changed = m.apply_edit(&MetaEdit { version: None, notes: Some("新备注".to_owned()) }).unwrap();
        assert!(changed);
        let out = String::from_utf8(m.to_bytes()).unwrap();
        assert!(out.contains("\r\nnotes=新备注\r\n"));
        assert!(out.contains("\r\nversion=1.2.3\r\n"));
        assert_eq!(m.meta().comments.as_deref(), Some("作者留下的说明"));
    }

    #[test]
    fn clearing_notes_writes_empty_value_but_missing_empty_key_is_not_added() {
        let mut m = MetaIni::from_str(SAMPLE);
        assert!(m.set_notes("").unwrap());
        let out = String::from_utf8(m.to_bytes()).unwrap();
        assert!(out.contains("\r\nnotes=\r\n"));
        assert_eq!(m.meta().notes.as_deref(), Some(""));
        // 缺失键 + 空值 → 不新增
        let mut bare = MetaIni::from_str("[General]\r\nversion=1\r\n");
        assert!(!bare.set_notes("").unwrap());
        assert_eq!(String::from_utf8(bare.to_bytes()).unwrap(), "[General]\r\nversion=1\r\n");
    }

    #[test]
    fn inserting_missing_version_goes_after_last_general_entry() {
        let raw = "[General]\r\nmodid=1\r\n\r\n[installedFiles]\r\nsize=0\r\n";
        let mut m = MetaIni::from_str(raw);
        assert!(m.set_version("0.9").unwrap());
        let out = String::from_utf8(m.to_bytes()).unwrap();
        assert_eq!(out, "[General]\r\nmodid=1\r\nversion=0.9\r\n\r\n[installedFiles]\r\nsize=0\r\n");
    }

    #[test]
    fn non_editable_keys_are_rejected_with_chinese_message() {
        let mut m = MetaIni::from_str(SAMPLE);
        let err = m.set_editable("modid", "999").unwrap_err();
        assert_eq!(err, MetaEditError::NotEditable("modid".to_owned()));
        assert!(err.to_string().contains("不允许"));
        assert!(m.set_editable("color", "x").is_err());
        assert_eq!(m.to_bytes(), SAMPLE.as_bytes());
        assert_eq!(EDITABLE_META_KEYS, ["version", "notes"]);
    }

    #[test]
    fn optional_esps_roundtrip_and_remove() {
        let mut m = MetaIni::from_str(SAMPLE);
        assert!(m.meta().optional_esps.is_empty());
        assert!(m.set_optional_esps(&["A.esp".into(), "B.esl".into()]));
        assert_eq!(m.meta().optional_esps, vec!["A.esp", "B.esl"]);
        assert!(!m.set_optional_esps(&["A.esp".into(), "B.esl".into()]));
        let out = String::from_utf8(m.to_bytes()).unwrap();
        assert!(out.contains("optionalESPs=\"A.esp,B.esl\""));
        assert!(out.contains("color=@Variant(\\0\\0\\0\\x43"), "其余字段保持不变");
        assert!(m.set_optional_esps(&[]));
        assert!(m.meta().optional_esps.is_empty());
        assert!(!String::from_utf8(m.to_bytes()).unwrap().contains("optionalESPs"));
    }

    #[test]
    fn game_version_constraint_fields_are_parsed() {
        let m = MetaIni::from_str(
            "[General]\ngameVersion=1.6.1170\nminGameVersion=1.6.0\nmaxGameVersion=1.7.0\n",
        );
        let meta = m.meta();
        assert_eq!(meta.game_version.as_deref(), Some("1.6.1170"));
        assert_eq!(meta.min_game_version.as_deref(), Some("1.6.0"));
        assert_eq!(meta.max_game_version.as_deref(), Some("1.7.0"));
    }

    #[test]
    fn empty_meta_reads_all_none_and_can_add_version() {
        let mut m = MetaIni::empty();
        let meta = m.meta();
        assert_eq!(meta, ModMeta::default());
        assert!(m.set_version("1.0").unwrap());
        assert_eq!(String::from_utf8(m.to_bytes()).unwrap(), "[General]\r\nversion=1.0\r\n");
    }

    #[test]
    fn from_text_file_preserves_bom_and_line_endings() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("[General]\nnotes=旧\nversion=1\n".as_bytes());
        let tf = TextFile::parse(&bytes).unwrap();
        let mut m = MetaIni::from_text_file(tf);
        assert_eq!(m.to_bytes(), bytes);
        m.set_notes("新").unwrap();
        let out = m.to_bytes();
        assert_eq!(&out[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(String::from_utf8(out).unwrap().contains("notes=新\n"));
    }
}