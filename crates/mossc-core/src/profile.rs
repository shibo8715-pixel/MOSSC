//! Profile 级 `settings.ini`：自定义输出目录（`[custom_overwrites]`）与本地存档/设置开关。
//!
//! 规则（主文档 3.2 / 4.2）：
//! - `[General]`：`LocalSaves`、`LocalSettings` **未显式写 false 时默认 true**；
//!   `AutomaticArchiveInvalidation` 读取为可选布尔；
//! - `[custom_overwrites]`：键 = 程序标题，值 = 模组目录名；
//! - 写入：空值删除键；程序标题改名时把旧键迁移到新键；拒绝非法名称与不存在的模组；
//! - 只重写被改动的行，其余内容逐字节保留。

use std::collections::BTreeMap;
use std::fmt;

use crate::ini::IniDoc;
use crate::text::{TextError, TextFile};

pub const SECTION_GENERAL: &str = "General";
pub const SECTION_CUSTOM_OVERWRITES: &str = "custom_overwrites";

/// 读取得到的 profile 设置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSettings {
    /// 未显式 false 时默认 true。
    pub local_saves: bool,
    /// 未显式 false 时默认 true。
    pub local_settings: bool,
    /// `AutomaticArchiveInvalidation`（缺失为 `None`）。
    pub automatic_archive_invalidation: Option<bool>,
    /// 程序标题 → 模组目录名（跳过空值；保持文件顺序）。
    pub custom_overwrites: BTreeMap<String, String>,
}

impl Default for ProfileSettings {
    fn default() -> Self {
        Self {
            local_saves: true,
            local_settings: true,
            automatic_archive_invalidation: None,
            custom_overwrites: BTreeMap::new(),
        }
    }
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

/// profile `settings.ini` 编辑错误（中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileEditError {
    InvalidTitle(String),
    InvalidModName(String),
    ModNotFound(String),
}

impl fmt::Display for ProfileEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfileEditError::InvalidTitle(t) => write!(f, "程序标题“{t}”无效"),
            ProfileEditError::InvalidModName(m) => write!(f, "模组名“{m}”无效（不能为空、不能含路径分隔符或控制字符）"),
            ProfileEditError::ModNotFound(m) => write!(f, "模组“{m}”不存在，无法设为自定义输出目录"),
        }
    }
}

impl std::error::Error for ProfileEditError {}

/// 校验模组目录名是否合法（不依赖磁盘列表的纯语法检查）。
pub fn validate_mod_name(name: &str) -> Result<(), ProfileEditError> {
    let bad = name.is_empty()
        || name.trim() != name
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\n')
        || name.contains('\r')
        || name.contains('\0')
        || name.contains(':')
        || name.contains('*')
        || name.contains('?')
        || name.contains('"')
        || name.contains('<')
        || name.contains('>')
        || name.contains('|');
    if bad {
        Err(ProfileEditError::InvalidModName(name.to_owned()))
    } else {
        Ok(())
    }
}

fn validate_title(title: &str) -> Result<(), ProfileEditError> {
    if title.trim().is_empty()
        || title.trim() != title
        || title.contains('\n')
        || title.contains('\r')
        || title.contains('\0')
    {
        Err(ProfileEditError::InvalidTitle(title.to_owned()))
    } else {
        Ok(())
    }
}

/// 无损 profile `settings.ini` 文档。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSettingsFile {
    doc: IniDoc,
}

impl ProfileSettingsFile {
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

    /// 读取当前 profile 设置。
    pub fn settings(&self) -> ProfileSettings {
        let bool_of = |key: &str, default: bool| -> bool {
            self.doc
                .get_value(SECTION_GENERAL, key)
                .and_then(|v| parse_bool(&v.as_string()))
                .unwrap_or(default)
        };
        let auto = self
            .doc
            .get_value(SECTION_GENERAL, "AutomaticArchiveInvalidation")
            .and_then(|v| parse_bool(&v.as_string()));
        let mut custom_overwrites = BTreeMap::new();
        let mut seen: Vec<String> = Vec::new();
        for (key, raw) in self.doc.entries(SECTION_CUSTOM_OVERWRITES) {
            if seen.contains(&key) {
                continue;
            }
            seen.push(key.clone());
            let value = self
                .doc
                .get_value(SECTION_CUSTOM_OVERWRITES, &key)
                .map(|v| v.as_string())
                .unwrap_or(raw)
                .trim()
                .to_owned();
            if !value.is_empty() {
                custom_overwrites.insert(key, value);
            }
        }
        ProfileSettings {
            local_saves: bool_of("LocalSaves", true),
            local_settings: bool_of("LocalSettings", true),
            automatic_archive_invalidation: auto,
            custom_overwrites,
        }
    }

    /// 当前某程序标题的输出模组（无则 `None`）。
    pub fn custom_overwrite_for(&self, title: &str) -> Option<String> {
        self.settings().custom_overwrites.get(title).cloned()
    }

    /// 写入 `[General]` 下的已知布尔开关（配置档案管理器使用）。
    pub fn set_general_bool(&mut self, key: &str, value: bool) {
        if matches!(key, "LocalSaves" | "LocalSettings" | "AutomaticArchiveInvalidation") {
            self.doc
                .set_string(SECTION_GENERAL, key, if value { "true" } else { "false" });
        }
    }

    /// 设置/清除某程序标题的自定义输出模组：
    /// - `Some(mod_name)`：校验名称合法且存在于 `existing_mods`（不区分大小写，写入规范名）；
    /// - `None`：空值删除该键；
    /// 返回文档是否发生变化。
    pub fn set_custom_overwrite(
        &mut self,
        title: &str,
        mod_name: Option<&str>,
        existing_mods: &[String],
    ) -> Result<bool, ProfileEditError> {
        validate_title(title)?;
        match mod_name {
            None => {
                let existed = self.doc.get_raw(SECTION_CUSTOM_OVERWRITES, title).is_some();
                if existed {
                    while self.doc.remove_key(SECTION_CUSTOM_OVERWRITES, title) {}
                }
                Ok(existed)
            }
            Some(name) => {
                // 空串/首尾空白/路径分隔符等一律拒绝；“空值删除键”由调用方传 None 表达
                validate_mod_name(name)?;
                let canonical = existing_mods
                    .iter()
                    .find(|m| m.eq_ignore_ascii_case(name))
                    .ok_or_else(|| ProfileEditError::ModNotFound(name.to_owned()))?;
                let current = self
                    .doc
                    .get_value(SECTION_CUSTOM_OVERWRITES, title)
                    .map(|v| v.as_string().trim().to_owned());
                if current.as_deref() == Some(canonical.as_str()) {
                    return Ok(false);
                }
                self.doc.set_string(SECTION_CUSTOM_OVERWRITES, title, canonical);
                Ok(true)
            }
        }
    }

    /// 程序标题改名：把 `old_title` 对应的自定义输出迁移到 `new_title` 键。
    /// 旧键不存在或新旧相同 → 无变化返回 `false`；新键已存在时以旧键的值覆盖。
    pub fn rename_overwrite_executable(
        &mut self,
        old_title: &str,
        new_title: &str,
        existing_mods: &[String],
    ) -> Result<bool, ProfileEditError> {
        validate_title(new_title)?;
        if old_title == new_title {
            return Ok(false);
        }
        let Some(raw_value) = self
            .doc
            .get_value(SECTION_CUSTOM_OVERWRITES, old_title)
            .map(|v| v.as_string().trim().to_owned())
        else {
            return Ok(false);
        };
        let value = if raw_value.is_empty() {
            // 旧键为空值：仅清理旧键
            self.doc.remove_key(SECTION_CUSTOM_OVERWRITES, old_title);
            return Ok(true);
        } else {
            validate_mod_name(&raw_value)?;
            existing_mods
                .iter()
                .find(|m| m.eq_ignore_ascii_case(&raw_value))
                .cloned()
                .ok_or_else(|| ProfileEditError::ModNotFound(raw_value.clone()))?
        };
        while self.doc.remove_key(SECTION_CUSTOM_OVERWRITES, old_title) {}
        self.doc.set_string(SECTION_CUSTOM_OVERWRITES, new_title, &value);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[General]\r\n\
LocalSaves=true\r\n\
LocalSettings=true\r\n\
AutomaticArchiveInvalidation=true\r\n\
\r\n\
[custom_overwrites]\r\n\
FasterNGIO=T08-Grass Cache\r\n\
LandscapeFixer=T07-LandscapeFixer Output\r\n\
Pandora=T06-Pandora Output\r\n";

    fn mods() -> Vec<String> {
        vec![
            "T06-Pandora Output".to_owned(),
            "T07-LandscapeFixer Output".to_owned(),
            "T08-Grass Cache".to_owned(),
            "新输出目录".to_owned(),
        ]
    }

    #[test]
    fn reads_sample_and_roundtrips_exact() {
        let f = ProfileSettingsFile::parse(SAMPLE.as_bytes()).unwrap();
        let s = f.settings();
        assert!(s.local_saves);
        assert!(s.local_settings);
        assert_eq!(s.automatic_archive_invalidation, Some(true));
        assert_eq!(s.custom_overwrites.len(), 3);
        assert_eq!(
            s.custom_overwrites.get("FasterNGIO").map(|v| v.as_str()),
            Some("T08-Grass Cache")
        );
        assert_eq!(f.custom_overwrite_for("Pandora").as_deref(), Some("T06-Pandora Output"));
        assert_eq!(f.custom_overwrite_for("SKSE"), None);
        assert_eq!(f.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn local_flags_default_true_unless_explicit_false() {
        assert_eq!(ProfileSettingsFile::empty().settings(), ProfileSettings::default());
        let missing = ProfileSettingsFile::from_str("[General]\r\nLocalSaves=false\r\n");
        let s = missing.settings();
        assert!(!s.local_saves);
        assert!(s.local_settings, "未写 LocalSettings 必须默认 true");
        assert_eq!(s.automatic_archive_invalidation, None);
        let explicit_false = ProfileSettingsFile::from_str(
            "[General]\r\nLocalSaves=False\r\nLocalSettings=false\r\nAutomaticArchiveInvalidation=false\r\n",
        );
        let s2 = explicit_false.settings();
        assert!(!s2.local_saves && !s2.local_settings);
        assert_eq!(s2.automatic_archive_invalidation, Some(false));
        let garbage = ProfileSettingsFile::from_str("[General]\r\nLocalSaves=maybe\r\n");
        assert!(garbage.settings().local_saves, "非布尔值按缺省 true");
    }

    #[test]
    fn set_custom_overwrite_adds_and_keeps_other_lines() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        assert!(f.set_custom_overwrite("SKSE", Some("新输出目录"), &mods()).unwrap());
        let out = String::from_utf8(f.to_bytes()).unwrap();
        assert!(out.contains("Pandora=T06-Pandora Output\r\nSKSE=新输出目录\r\n"), "{out}");
        assert!(out.starts_with("[General]\r\nLocalSaves=true\r\n"));
        assert_eq!(f.custom_overwrite_for("SKSE").as_deref(), Some("新输出目录"));
    }

    #[test]
    fn set_custom_overwrite_uses_canonical_case_and_same_value_noop() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        // 用不同大小写匹配现有模组，写入规范名
        assert!(f.set_custom_overwrite("SKSE", Some("t06-pandora output"), &mods()).unwrap());
        assert_eq!(f.custom_overwrite_for("SKSE").as_deref(), Some("T06-Pandora Output"));
        let bytes = f.to_bytes();
        assert!(!f.set_custom_overwrite("SKSE", Some("T06-Pandora Output"), &mods()).unwrap());
        assert_eq!(f.to_bytes(), bytes);
        // 已存在且值相同 → 无变化
        assert!(!f.set_custom_overwrite("Pandora", Some("T06-Pandora Output"), &mods()).unwrap());
        assert_eq!(f.to_bytes(), bytes);
    }

    #[test]
    fn set_custom_overwrite_empty_value_deletes_key() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        assert!(f.set_custom_overwrite("Pandora", None, &mods()).unwrap());
        let out = String::from_utf8(f.to_bytes()).unwrap();
        assert!(!out.contains("Pandora="));
        assert!(out.contains("FasterNGIO=T08-Grass Cache\r\n"));
        assert_eq!(f.settings().custom_overwrites.len(), 2);
        assert!(!f.set_custom_overwrite("Pandora", None, &mods()).unwrap());
        // 空字符串不视为删除键：删除必须传 None
        let mut f2 = ProfileSettingsFile::from_str(SAMPLE);
        assert!(matches!(
            f2.set_custom_overwrite("Pandora", Some("   "), &mods()),
            Err(ProfileEditError::InvalidModName(_))
        ));
        assert_eq!(f2.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn set_custom_overwrite_rejects_illegal_names_and_missing_mods() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        for bad in ["", "  ", "a/b", "a\\b", "..", ".", "bad:name", "bad*name", " bad", "bad\nname"] {
            let err = f.set_custom_overwrite("SKSE", Some(bad), &mods()).unwrap_err();
            assert!(matches!(err, ProfileEditError::InvalidModName(_)), "bad={bad:?} err={err:?}");
        }
        let err = f.set_custom_overwrite("SKSE", Some("不存在的模组"), &mods()).unwrap_err();
        assert_eq!(err, ProfileEditError::ModNotFound("不存在的模组".to_owned()));
        assert!(err.to_string().contains("不存在"));
        // 非法标题
        assert!(matches!(
            f.set_custom_overwrite("", Some("新输出目录"), &mods()),
            Err(ProfileEditError::InvalidTitle(_))
        ));
        assert!(matches!(
            f.set_custom_overwrite("bad\ntitle", Some("新输出目录"), &mods()),
            Err(ProfileEditError::InvalidTitle(_))
        ));
        assert_eq!(f.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn title_rename_migrates_key_and_removes_old() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        assert!(f.rename_overwrite_executable("Pandora", "Pandora 新", &mods()).unwrap());
        let s = f.settings();
        assert_eq!(s.custom_overwrites.get("Pandora 新").map(|v| v.as_str()), Some("T06-Pandora Output"));
        assert!(!s.custom_overwrites.contains_key("Pandora"));
        let out = String::from_utf8(f.to_bytes()).unwrap();
        assert!(out.contains("FasterNGIO=T08-Grass Cache\r\n"));
        assert!(out.contains("LandscapeFixer=T07-LandscapeFixer Output\r\n"));
        assert!(out.contains("Pandora 新=T06-Pandora Output\r\n"));
        // 新标题带空格/中文可被 QSettings 编码并读回
        assert_eq!(f.custom_overwrite_for("Pandora 新").as_deref(), Some("T06-Pandora Output"));
    }

    #[test]
    fn title_rename_noop_cases_and_validation() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        let bytes = f.to_bytes();
        assert!(!f.rename_overwrite_executable("NoSuchTool", "NewTitle", &mods()).unwrap());
        assert!(!f.rename_overwrite_executable("Pandora", "Pandora", &mods()).unwrap());
        assert_eq!(f.to_bytes(), bytes);
        assert!(matches!(
            f.rename_overwrite_executable("Pandora", "  ", &mods()),
            Err(ProfileEditError::InvalidTitle(_))
        ));
        assert_eq!(f.to_bytes(), bytes);
    }

    #[test]
    fn title_rename_into_existing_key_overwrites_target() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        assert!(f.rename_overwrite_executable("Pandora", "FasterNGIO", &mods()).unwrap());
        let s = f.settings();
        assert_eq!(s.custom_overwrites.get("FasterNGIO").map(|v| v.as_str()), Some("T06-Pandora Output"));
        assert!(!s.custom_overwrites.contains_key("Pandora"));
        assert_eq!(s.custom_overwrites.len(), 2);
    }

    #[test]
    fn rename_rejects_missing_mod_referenced_by_old_key() {
        let mut f = ProfileSettingsFile::from_str(SAMPLE);
        let err = f.rename_overwrite_executable("Pandora", "NewTitle", &["别的模组".to_owned()]).unwrap_err();
        assert_eq!(err, ProfileEditError::ModNotFound("T06-Pandora Output".to_owned()));
        // 失败时文档保持不变
        assert_eq!(f.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn set_creates_missing_section_and_rename_with_empty_old_value_cleans_up() {
        let mut f = ProfileSettingsFile::from_str("[General]\r\nLocalSaves=false\r\n");
        assert!(f.set_custom_overwrite("Pandora", Some("T06-Pandora Output"), &mods()).unwrap());
        let out = String::from_utf8(f.to_bytes()).unwrap();
        assert!(out.ends_with("[custom_overwrites]\r\nPandora=T06-Pandora Output\r\n"), "{out}");

        let mut g = ProfileSettingsFile::from_str("[custom_overwrites]\r\nOld=\r\nKeep=X\r\n");
        assert!(g.rename_overwrite_executable("Old", "New", &mods()).unwrap());
        let out2 = String::from_utf8(g.to_bytes()).unwrap();
        assert!(!out2.contains("Old="));
        assert!(!out2.contains("New="));
        assert!(out2.contains("Keep=X\r\n"));
    }

    #[test]
    fn validate_mod_name_accepts_normal_names() {
        for ok in ["T06-Pandora Output", "中文 模组 (1)", "Mod.v2", "A&B", "a=b;c"] {
            assert!(validate_mod_name(ok).is_ok(), "应合法：{ok}");
        }
    }
}