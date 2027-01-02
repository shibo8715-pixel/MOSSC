//! 实例配置 `MOSSC.ini` 的**白名单**读取与受控编辑。
//!
//! 新实例统一使用 MOSSC 的配置文件名 `MOSSC.ini`；读取层同时兼容旧版
//! `ModOrganizer.ini` 文件名与内容结构，加载时可无损迁移为 `MOSSC.ini`。
//!
//! 只读取/暴露以下字段（其余节与键保留在文档中，但**绝不解析、不打印、不外泄**）：
//! - `[General]`：`gameName`、`version`、`selected_profile`、`gamePath`、`base_directory`、`language`；
//! - `[customExecutables]`：`<编号>\title`、`<编号>\binary`、`<编号>\arguments`、
//!   `<编号>\workingDirectory`。
//!
//! 编辑只改指定编号的这 4 个键，保留其他节/键/注释/行尾；路径统一正斜杠。

use std::fmt;

use crate::ini::IniDoc;
use crate::text::{TextError, TextFile};


/// MOSSC 实例配置文件名（新实例与迁移后的统一名称）。
pub const INSTANCE_INI_FILE: &str = "MOSSC.ini";

/// 旧版实例配置文件名，仅用于兼容读取与自动迁移。
pub const LEGACY_INSTANCE_INI_FILE: &str = "ModOrganizer.ini";

/// 可编辑的可执行项字段。
pub const EXECUTABLE_EDIT_KEYS: [&str; 4] = ["title", "binary", "arguments", "workingDirectory"];

/// 归一化 Windows 路径字符串为引擎内部统一的正斜杠形式：
/// - 折叠连续反斜杠/正斜杠（Qt INI 双反斜杠、手写多斜杠）；
/// - UNC 前缀 `\\server\share` 保留为 `//server/share`；
/// - 去掉末尾多余斜杠（盘符根 `F:/` 保留）。
pub fn normalize_windows_path_str(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    let unc = {
        let lead = t.chars().take_while(|&c| c == '\\' || c == '/').count();
        lead >= 2
    };
    let rest = if unc {
        t.trim_start_matches(['\\', '/'])
    } else {
        t
    };
    let mut out = String::with_capacity(rest.len() + 2);
    if unc {
        out.push_str("//");
    }
    let mut prev_slash = false;
    for c in rest.chars() {
        if c == '\\' || c == '/' {
            if prev_slash {
                continue;
            }
            out.push('/');
            prev_slash = true;
        } else {
            out.push(c);
            prev_slash = false;
        }
    }
    // 去末尾斜杠，但保留盘符根（如 F:/ 或 //）
    while out.len() > 1 && out.ends_with('/') {
        let bytes = out.as_bytes();
        if bytes.len() == 3 && bytes[1] == b':' {
            break;
        }
        if out == "//" {
            break;
        }
        out.pop();
    }
    out
}

/// 可执行程序条目（只包含 4 个可编辑白名单字段）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecutableEntry {
    /// 编号（`[customExecutables]` 中的 `<编号>\...`）。
    pub id: u16,
    pub title: String,
    pub binary: String,
    pub arguments: String,
    pub working_directory: String,
}

/// 白名单读取得到的实例配置。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InstanceConfig {
    pub game_name: Option<String>,
    pub version: Option<String>,
    pub selected_profile: Option<String>,
    pub game_path: Option<String>,
    pub base_directory: Option<String>,
    /// 实例级自定义模组目录（`[Settings] mods_directory`，缺省为 `<base_directory>/mods`）。
    pub mods_directory: Option<String>,
    /// 实例级自定义 Overwrite 目录（`[Settings] overwrite_directory`，缺省为 `<base_directory>/overwrite`）。
    pub overwrite_directory: Option<String>,
    pub language: Option<String>,
    pub executables: Vec<ExecutableEntry>,
}

impl InstanceConfig {
    pub fn executable(&self, id: u16) -> Option<&ExecutableEntry> {
        self.executables.iter().find(|e| e.id == id)
    }

    pub fn executable_by_title(&self, title: &str) -> Option<&ExecutableEntry> {
        self.executables.iter().find(|e| e.title == title)
    }

    /// 白名单字段快照（键 → 值），用于诊断输出；只含 `[General]` 白名单键。
    pub fn whitelist_general_snapshot(&self) -> Vec<(&'static str, String)> {
        vec![
            ("gameName", self.game_name.clone().unwrap_or_default()),
            ("version", self.version.clone().unwrap_or_default()),
            ("selected_profile", self.selected_profile.clone().unwrap_or_default()),
            ("gamePath", self.game_path.clone().unwrap_or_default()),
            ("base_directory", self.base_directory.clone().unwrap_or_default()),
            ("language", self.language.clone().unwrap_or_default()),
        ]
    }
}

/// 可执行项编辑载荷（4 个字段全量替换）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecutableEdit {
    pub title: String,
    pub binary: String,
    pub arguments: String,
    pub working_directory: String,
}

impl ExecutableEdit {
    pub fn new(title: &str, binary: &str, arguments: &str, working_directory: &str) -> Self {
        Self {
            title: title.to_owned(),
            binary: binary.to_owned(),
            arguments: arguments.to_owned(),
            working_directory: working_directory.to_owned(),
        }
    }
}

/// 编辑错误（中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceEditError {
    InvalidArgument(String),
    ExecutableNotFound(u16),
    InvalidField { field: &'static str, reason: &'static str },
}

impl fmt::Display for InstanceEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstanceEditError::InvalidArgument(m) => write!(f, "参数无效：{m}"),
            InstanceEditError::ExecutableNotFound(id) => {
                write!(f, "实例配置中不存在编号为 {id} 的可执行程序")
            }
            InstanceEditError::InvalidField { field, reason } => {
                write!(f, "字段“{field}”无效：{reason}")
            }
        }
    }
}

impl std::error::Error for InstanceEditError {}

/// 实例 INI 文件：保留完整原始文档，但只按白名单对外暴露。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceFile {
    doc: IniDoc,
}

const SECTION_GENERAL: &str = "General";
const SECTION_SETTINGS: &str = "Settings";
const SECTION_EXECUTABLES: &str = "customExecutables";

impl InstanceFile {
    pub fn empty() -> Self {
        Self { doc: IniDoc::empty() }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        Ok(Self { doc: IniDoc::parse(bytes)? })
    }

    pub fn from_str(text: &str) -> Self {
        Self { doc: IniDoc::from_str(text) }
    }

    pub fn to_text_file(&self) -> TextFile {
        self.doc.to_text_file()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.doc.to_bytes()
    }

    /// 白名单读取当前实例配置。
    pub fn config(&self) -> InstanceConfig {
        let get = |k: &str| {
            self.doc
                .get_string(SECTION_GENERAL, k)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        // base_directory 与 language 在实例配置中位于 [Settings]（见下方 SAMPLE）；
        // 为兼容手写配置，[Settings] 缺失时回退读取 [General]。
        let get_setting = |k: &str| {
            self.doc
                .get_string(SECTION_SETTINGS, k)
                .or_else(|| self.doc.get_string(SECTION_GENERAL, k))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let path = |k: &str| get(k).map(|p| normalize_windows_path_str(&p));
        let mut by_id: std::collections::BTreeMap<u16, ExecutableEntry> = Default::default();
        for (key, raw_value) in self.doc.entries(SECTION_EXECUTABLES) {
            let Some((id_part, field)) = key.split_once('\\') else { continue };
            let Ok(id) = id_part.trim().parse::<u16>() else { continue };
            if !EXECUTABLE_EDIT_KEYS.contains(&field) {
                // 非白名单字段（hide/toolbar/...）直接跳过，不读取
                continue;
            }
            let value = self
                .doc
                .get_value(SECTION_EXECUTABLES, &key)
                .map(|v| v.as_string())
                .unwrap_or_else(|| raw_value.trim().to_owned());
            let entry = by_id.entry(id).or_insert_with(|| ExecutableEntry {
                id,
                ..Default::default()
            });
            let value = match field {
                "title" => value.trim().to_owned(),
                "binary" | "workingDirectory" => normalize_windows_path_str(&value),
                "arguments" => value,
                _ => unreachable!(),
            };
            match field {
                "title" => entry.title = value,
                "binary" => entry.binary = value,
                "arguments" => entry.arguments = value,
                "workingDirectory" => entry.working_directory = value,
                _ => {}
            }
        }
        InstanceConfig {
            game_name: get("gameName"),
            version: get("version"),
            selected_profile: get("selected_profile"),
            game_path: path("gamePath"),
            base_directory: get_setting("base_directory").map(|p| normalize_windows_path_str(&p)),
            mods_directory: get_setting("mods_directory")
                .map(|p| normalize_windows_path_str(&p)),
            overwrite_directory: get_setting("overwrite_directory")
                .map(|p| normalize_windows_path_str(&p)),
            language: get_setting("language"),
            executables: by_id.into_values().collect(),
        }
    }

    /// 是否已存在某编号的可执行项（任意 `id\...` 键）。
    fn has_executable(&self, id: u16) -> bool {
        let prefix = format!("{id}\\");
        self.doc
            .entries(SECTION_EXECUTABLES)
            .iter()
            .any(|(k, _)| k.starts_with(&prefix))
    }

    fn validate_text(field: &'static str, value: &str, allow_empty: bool) -> Result<(), InstanceEditError> {
        if !allow_empty && value.trim().is_empty() {
            return Err(InstanceEditError::InvalidField {
                field,
                reason: "不能为空",
            });
        }
        if value.contains('\n') || value.contains('\r') || value.contains('\0') {
            return Err(InstanceEditError::InvalidField {
                field,
                reason: "不能包含换行或 NUL 字符",
            });
        }
        Ok(())
    }

    /// 写入白名单内的实例级字符串字段（仅 `[General]` 的 `gamePath` / `selected_profile` / `gameName`）。
    pub fn set_general_string(&mut self, key: &str, value: &str) -> Result<(), InstanceEditError> {
        if !matches!(key, "gamePath" | "selected_profile" | "gameName") {
            return Err(InstanceEditError::InvalidArgument(format!(
                "不允许修改 [General] 键：{key}"
            )));
        }
        Self::validate_text("value", value, false)?;
        self.doc.set_string(SECTION_GENERAL, key, value);
        Ok(())
    }

    /// 写入白名单内的实例级路径字段（`[Settings]` 的 `base_directory` / `mods_directory` / `overwrite_directory`）。
    pub fn set_setting_string(&mut self, key: &str, value: &str) -> Result<(), InstanceEditError> {
        if !matches!(key, "base_directory" | "mods_directory" | "overwrite_directory") {
            return Err(InstanceEditError::InvalidArgument(format!(
                "不允许修改 [Settings] 键：{key}"
            )));
        }
        Self::validate_text("value", value, false)?;
        self.doc.set_string(SECTION_SETTINGS, key, value);
        Ok(())
    }

    /// 清除实例级可选目录覆写（`mods_directory` / `overwrite_directory`），回到默认目录。
    /// 返回是否实际移除了条目；`base_directory` 等必填字段不允许清除。
    pub fn clear_setting_string(&mut self, key: &str) -> Result<bool, InstanceEditError> {
        if !matches!(key, "mods_directory" | "overwrite_directory") {
            return Err(InstanceEditError::InvalidArgument(format!(
                "不允许清除 [Settings] 键：{key}"
            )));
        }
        let mut removed = false;
        while self.doc.remove_key(SECTION_SETTINGS, key) {
            removed = true;
        }
        while self.doc.remove_key(SECTION_GENERAL, key) {
            removed = true;
        }
        Ok(removed)
    }

    /// 编辑指定编号的 4 个键；只重写这 4 行，路径统一正斜杠；其余内容保持原样。
    pub fn set_executable(&mut self, id: u16, edit: &ExecutableEdit) -> Result<(), InstanceEditError> {
        if id == 0 {
            return Err(InstanceEditError::InvalidArgument(
                "可执行程序编号必须从 1 开始".to_owned(),
            ));
        }
        if !self.has_executable(id) {
            return Err(InstanceEditError::ExecutableNotFound(id));
        }
        self.write_executable(id, edit)
    }

    /// 追加一个新的自定义可执行程序（编号自动取现有最大编号 + 1），
    /// 若 `[customExecutables]` 存在 `size` 计数键则同步更新。返回新编号。
    pub fn add_executable(&mut self, edit: &ExecutableEdit) -> Result<u16, InstanceEditError> {
        let mut max_id = 0u16;
        for (key, _) in self.doc.entries(SECTION_EXECUTABLES) {
            let Some((id_part, _)) = key.split_once('\\') else {
                continue;
            };
            if let Ok(id) = id_part.trim().parse::<u16>() {
                max_id = max_id.max(id);
            }
        }
        let Some(new_id) = max_id.checked_add(1) else {
            return Err(InstanceEditError::InvalidArgument(
                "可执行程序编号已用尽".to_owned(),
            ));
        };
        self.write_executable(new_id, edit)?;
        if self.doc.get_string(SECTION_EXECUTABLES, "size").is_some() {
            let count = self.config().executables.len().to_string();
            self.doc.set_string(SECTION_EXECUTABLES, "size", &count);
        }
        Ok(new_id)
    }

    /// 移除指定编号的全部可执行程序键（`<编号>\*`），并同步更新 `size` 计数键。
    pub fn remove_executable(&mut self, id: u16) -> Result<(), InstanceEditError> {
        if id == 0 {
            return Err(InstanceEditError::InvalidArgument(
                "可执行程序编号必须从 1 开始".to_owned(),
            ));
        }
        if !self.has_executable(id) {
            return Err(InstanceEditError::ExecutableNotFound(id));
        }
        let prefix = format!("{id}\\");
        let keys: Vec<String> = self
            .doc
            .entries(SECTION_EXECUTABLES)
            .into_iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .map(|(k, _)| k)
            .collect();
        for key in keys {
            while self.doc.remove_key(SECTION_EXECUTABLES, &key) {}
        }
        if self.doc.get_string(SECTION_EXECUTABLES, "size").is_some() {
            let count = self.config().executables.len().to_string();
            self.doc.set_string(SECTION_EXECUTABLES, "size", &count);
        }
        Ok(())
    }

    /// 把 4 个白名单键写入 `[customExecutables]` 的指定编号。
    fn write_executable(&mut self, id: u16, edit: &ExecutableEdit) -> Result<(), InstanceEditError> {
        Self::validate_text("title", &edit.title, false)?;
        Self::validate_text("binary", &edit.binary, false)?;
        Self::validate_text("arguments", &edit.arguments, true)?;
        Self::validate_text("workingDirectory", &edit.working_directory, true)?;

        let title = edit.title.trim().to_owned();
        let binary = normalize_windows_path_str(&edit.binary);
        if binary.is_empty() {
            return Err(InstanceEditError::InvalidField {
                field: "binary",
                reason: "路径不能为空",
            });
        }
        let working_directory = normalize_windows_path_str(&edit.working_directory);
        let arguments = edit.arguments.trim().to_owned();

        self.doc
            .set_string(SECTION_EXECUTABLES, &format!("{id}\\title"), &title);
        self.doc
            .set_string(SECTION_EXECUTABLES, &format!("{id}\\binary"), &binary);
        self.doc
            .set_string(SECTION_EXECUTABLES, &format!("{id}\\arguments"), &arguments);
        self.doc.set_string(
            SECTION_EXECUTABLES,
            &format!("{id}\\workingDirectory"),
            &working_directory,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[General]\r\n\
gameName=Skyrim Special Edition\r\n\
selected_profile=@ByteArray(UK)\r\n\
gamePath=@ByteArray(D:\\\\GameRoot\\\\StockGame)\r\n\
game_edition=Steam\r\n\
version=2.5.2\r\n\
\r\n\
[Settings]\r\n\
base_directory=D:/GameRoot/Mod\r\n\
profile_local_inis=true\r\n\
language=zh_CN\r\n\
\r\n\
[customExecutables]\r\n\
size=2\r\n\
1\\title=SKSE\r\n\
1\\binary=D:/GameRoot/StockGame/skse64_loader.exe\r\n\
1\\arguments=\r\n\
1\\workingDirectory=D:\\\\GameRoot\\\\StockGame\r\n\
1\\hide=false\r\n\
2\\title=中文 工具\r\n\
2\\binary=D:/工具/run.exe\r\n\
2\\arguments=-a \"b c\"\r\n\
2\\workingDirectory=D:\\\\工具\\\\\r\n\
2\\ownicon=true\r\n\
\r\n\
[私密节]\r\n\
Mod%20Reference%20Data\\nexus_key=SECRET_VALUE_DO_NOT_LEAK\r\n";

    #[test]
    fn whitelist_reads_general_fields_and_paths_are_forward_slash() {
        let file = InstanceFile::from_str(SAMPLE);
        let c = file.config();
        assert_eq!(c.game_name.as_deref(), Some("Skyrim Special Edition"));
        assert_eq!(c.version.as_deref(), Some("2.5.2"));
        assert_eq!(c.selected_profile.as_deref(), Some("UK"));
        assert_eq!(c.game_path.as_deref(), Some("D:/GameRoot/StockGame"));
        // base_directory/language 位于 [Settings]：白名单读取覆盖这两个键
        assert_eq!(c.base_directory.as_deref(), Some("D:/GameRoot/Mod"));
        assert_eq!(c.language.as_deref(), Some("zh_CN"));
    }

    #[test]
    fn reads_executables_sorted_by_id_with_normalized_paths() {
        let c = InstanceFile::from_str(SAMPLE).config();
        assert_eq!(c.executables.len(), 2);
        let e1 = c.executable(1).unwrap();
        assert_eq!(e1.title, "SKSE");
        assert_eq!(e1.binary, "D:/GameRoot/StockGame/skse64_loader.exe");
        assert_eq!(e1.arguments, "");
        assert_eq!(e1.working_directory, "D:/GameRoot/StockGame");
        let e2 = c.executable(2).unwrap();
        assert_eq!(e2.title, "中文 工具");
        assert_eq!(e2.binary, "D:/工具/run.exe");
        assert_eq!(e2.arguments, "-a \"b c\"");
        assert_eq!(e2.working_directory, "D:/工具");
        assert!(c.executable_by_title("SKSE").is_some());
        assert!(c.executable(3).is_none());
    }

    #[test]
    fn whitelist_snapshot_never_contains_private_sections() {
        let file = InstanceFile::from_str(SAMPLE);
        let snap = file.config().whitelist_general_snapshot();
        assert_eq!(snap.len(), 6);
        let joined: String = snap.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert!(!joined.contains("SECRET"));
        // 私有节仍保留在文档里（无损），但不出现在白名单视图
        let raw = String::from_utf8(file.to_bytes()).unwrap();
        assert!(raw.contains("SECRET_VALUE_DO_NOT_LEAK"));
    }

    #[test]
    fn unmodified_document_roundtrips_byte_exact() {
        let file = InstanceFile::from_str(SAMPLE);
        assert_eq!(file.to_bytes(), SAMPLE.as_bytes());
        let parsed = InstanceFile::parse(SAMPLE.as_bytes()).unwrap();
        assert_eq!(parsed.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn edit_changes_only_target_executable_four_keys() {
        let mut file = InstanceFile::from_str(SAMPLE);
        let edit = ExecutableEdit::new(
            "新标题",
            r"D:\GameData\New\Program.exe",
            "-foo=bar;baz",
            r"D:\GameData\New\\",
        );
        file.set_executable(2, &edit).unwrap();
        let out = String::from_utf8(file.to_bytes()).unwrap();
        assert!(out.contains("2\\title=新标题\r\n"));
        assert!(out.contains("2\\binary=D:/GameData/New/Program.exe\r\n"));
        assert!(out.contains("2\\workingDirectory=D:/GameData/New\r\n"));
        // 含 ; = 的参数应被引号包裹转义
        assert!(out.contains("2\\arguments=\"-foo=bar;baz\"\r\n"), "{out}");
        // 未编辑的编号 1 保持逐字节原样
        assert!(out.contains("1\\workingDirectory=D:\\\\GameRoot\\\\StockGame\r\n"));
        assert!(out.contains("1\\hide=false\r\n"));
        assert!(out.contains("2\\ownicon=true\r\n"));
        assert!(out.contains("[私密节]\r\nMod%20Reference%20Data\\nexus_key=SECRET_VALUE_DO_NOT_LEAK\r\n"));
        assert!(out.starts_with("[General]\r\ngameName=Skyrim Special Edition\r\n"));

        // 读回验证
        let c = file.config();
        let e2 = c.executable(2).unwrap();
        assert_eq!(e2.title, "新标题");
        assert_eq!(e2.binary, "D:/GameData/New/Program.exe");
        assert_eq!(e2.arguments, "-foo=bar;baz");
        assert_eq!(e2.working_directory, "D:/GameData/New");
        assert_eq!(c.executable(1).unwrap().title, "SKSE");
    }

    #[test]
    fn edit_rejects_zero_and_unknown_id() {
        let mut file = InstanceFile::from_str(SAMPLE);
        let edit = ExecutableEdit::new("x", "C:/x.exe", "", "C:/");
        assert!(matches!(
            file.set_executable(0, &edit),
            Err(InstanceEditError::InvalidArgument(_))
        ));
        let err = file.set_executable(99, &edit).unwrap_err();
        assert_eq!(err, InstanceEditError::ExecutableNotFound(99));
        assert!(err.to_string().contains("不存在编号为 99"));
        assert_eq!(file.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn edit_validates_fields() {
        let mut file = InstanceFile::from_str(SAMPLE);
        let base = ExecutableEdit::new("t", "C:/x.exe", "", "C:/");
        let mut empty_title = base.clone();
        empty_title.title = "   ".to_owned();
        assert!(matches!(
            file.set_executable(1, &empty_title),
            Err(InstanceEditError::InvalidField { field: "title", .. })
        ));
        let mut newline = base.clone();
        newline.arguments = "a\nb".to_owned();
        assert!(matches!(
            file.set_executable(1, &newline),
            Err(InstanceEditError::InvalidField { field: "arguments", .. })
        ));
        let mut empty_binary = base.clone();
        empty_binary.binary = "  ".to_owned();
        assert!(matches!(
            file.set_executable(1, &empty_binary),
            Err(InstanceEditError::InvalidField { field: "binary", .. })
        ));
        assert_eq!(file.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn normalize_windows_path_folds_and_keeps_unc_and_drive_root() {
        assert_eq!(normalize_windows_path_str(r"D:\\GameRoot\\StockGame"), "D:/GameRoot/StockGame");
        assert_eq!(normalize_windows_path_str(r"D:/GameRoot///Mod\mods"), "D:/GameRoot/Mod/mods");
        assert_eq!(normalize_windows_path_str(r"\\\\server\\share\\dir"), "//server/share/dir");
        assert_eq!(normalize_windows_path_str("//server/share/"), "//server/share");
        assert_eq!(normalize_windows_path_str(r"F:\"), "F:/");
        assert_eq!(normalize_windows_path_str(r"F:\\\\"), "F:/");
        assert_eq!(normalize_windows_path_str("  C:/a/b/  "), "C:/a/b");
        assert_eq!(normalize_windows_path_str(""), "");
    }

    #[test]
    fn missing_general_fields_are_none() {
        let c = InstanceFile::from_str("[General]\r\nversion=2.5.2\r\n").config();
        assert_eq!(c.version.as_deref(), Some("2.5.2"));
        assert_eq!(c.game_name, None);
        assert_eq!(c.game_path, None);
        assert_eq!(c.base_directory, None);
        assert_eq!(c.language, None);
        assert!(c.executables.is_empty());
        // 手写配置把 base_directory 写在 [General] 时也能回退读到
        let c2 = InstanceFile::from_str("[General]\r\nbase_directory=D:/GameData/Mod\r\nlanguage=en_US\r\n")
            .config();
        assert_eq!(c2.base_directory.as_deref(), Some("D:/GameData/Mod"));
        assert_eq!(c2.language.as_deref(), Some("en_US"));
    }

    #[test]
    fn non_whitelisted_executable_keys_are_not_read_but_preserved() {
        let raw = "[customExecutables]\r\nsize=1\r\n1\\title=T\r\n1\\binary=C:/t.exe\r\n1\\steamAppID=12345\r\n1\\hide=true\r\n1\\ownicon=false\r\n";
        let mut file = InstanceFile::from_str(raw);
        let c = file.config();
        assert_eq!(c.executables.len(), 1);
        let e = &c.executables[0];
        assert_eq!(e.title, "T");
        assert_eq!(e.binary, "C:/t.exe");
        assert_eq!(e.working_directory, "");
        file.set_executable(1, &ExecutableEdit::new("T2", "C:/t2.exe", "-x", "C:/")).unwrap();
        let out = String::from_utf8(file.to_bytes()).unwrap();
        assert!(out.contains("1\\steamAppID=12345\r\n"));
        assert!(out.contains("1\\hide=true\r\n"));
        assert!(out.contains("1\\title=T2\r\n"));
        assert!(out.contains("1\\workingDirectory=C:/"));
    }

    #[test]
    fn set_executable_empty_working_directory_writes_empty_value() {
        let mut file = InstanceFile::from_str(SAMPLE);
        file.set_executable(1, &ExecutableEdit::new("SKSE", "C:/a/skse64_loader.exe", "", ""))
            .unwrap();
        let out = String::from_utf8(file.to_bytes()).unwrap();
        assert!(out.contains("1\\workingDirectory=\r\n"));
        let e = file.config().executable(1).unwrap().clone();
        assert_eq!(e.working_directory, "");
    }

    #[test]
    fn add_executable_appends_next_id_and_updates_size() {
        let mut file = InstanceFile::from_str(SAMPLE);
        let id = file
            .add_executable(&ExecutableEdit::new(
                "MO2 工具",
                r"D:\Tools\patched.exe",
                "-a",
                r"D:\Tools",
            ))
            .unwrap();
        assert_eq!(id, 3);
        let out = String::from_utf8(file.to_bytes()).unwrap();
        assert!(out.contains("size=3\r\n"), "{out}");
        assert!(out.contains("3\\title=MO2 工具\r\n"), "{out}");
        assert!(out.contains("3\\binary=D:/Tools/patched.exe\r\n"), "{out}");
        // 原条目与私有节仍逐字节保留
        assert!(out.contains("1\\hide=false\r\n"));
        assert!(out.contains("SECRET_VALUE_DO_NOT_LEAK"));
        let c = file.config();
        assert_eq!(c.executables.len(), 3);
        assert_eq!(c.executable(3).unwrap().title, "MO2 工具");
        // 再加一个得到编号 4
        let id2 = file
            .add_executable(&ExecutableEdit::new("另一个", "C:/b.exe", "", "C:/"))
            .unwrap();
        assert_eq!(id2, 4);
        assert!(String::from_utf8(file.to_bytes()).unwrap().contains("size=4\r\n"));
    }

    #[test]
    fn add_executable_creates_section_when_missing() {
        let mut file = InstanceFile::from_str("[General]\r\ngameName=Skyrim Special Edition\r\n");
        let id = file
            .add_executable(&ExecutableEdit::new("SKSE", "C:/g/skse64_loader.exe", "", "C:/g"))
            .unwrap();
        assert_eq!(id, 1);
        let c = file.config();
        assert_eq!(c.executables.len(), 1);
        assert_eq!(c.executable(1).unwrap().binary, "C:/g/skse64_loader.exe");
    }

    #[test]
    fn remove_executable_drops_only_target_keys_and_updates_size() {
        let mut file = InstanceFile::from_str(SAMPLE);
        file.remove_executable(2).unwrap();
        let out = String::from_utf8(file.to_bytes()).unwrap();
        assert!(out.contains("size=1\r\n"), "{out}");
        assert!(!out.contains("2\\title="), "{out}");
        assert!(!out.contains("2\\ownicon=true"), "{out}");
        assert!(out.contains("1\\title=SKSE\r\n"), "{out}");
        assert!(out.contains("1\\hide=false\r\n"), "{out}");
        assert!(out.contains("SECRET_VALUE_DO_NOT_LEAK"));
        let c = file.config();
        assert_eq!(c.executables.len(), 1);
        assert_eq!(c.executable(1).unwrap().title, "SKSE");
        assert_eq!(c.executable(2), None);
        assert!(matches!(
            file.remove_executable(2),
            Err(InstanceEditError::ExecutableNotFound(2))
        ));
        assert!(matches!(
            file.remove_executable(0),
            Err(InstanceEditError::InvalidArgument(_))
        ));
    }

    #[test]
    fn directory_overrides_roundtrip_and_clear() {
        let mut file = InstanceFile::from_str(SAMPLE);
        let c = file.config();
        assert_eq!(c.mods_directory, None);
        assert_eq!(c.overwrite_directory, None);
        file.set_setting_string("mods_directory", r"D:\GameRoot\MyMods")
            .unwrap();
        file.set_setting_string("overwrite_directory", r"D:\GameRoot\MyOverwrite")
            .unwrap();
        let c = file.config();
        assert_eq!(c.mods_directory.as_deref(), Some("D:/GameRoot/MyMods"));
        assert_eq!(c.overwrite_directory.as_deref(), Some("D:/GameRoot/MyOverwrite"));
        assert!(file.clear_setting_string("mods_directory").unwrap());
        assert!(!file.clear_setting_string("mods_directory").unwrap());
        let c = file.config();
        assert_eq!(c.mods_directory, None);
        assert_eq!(c.overwrite_directory.as_deref(), Some("D:/GameRoot/MyOverwrite"));
        assert!(matches!(
            file.clear_setting_string("base_directory"),
            Err(InstanceEditError::InvalidArgument(_))
        ));
        assert!(matches!(
            file.set_setting_string("unknown_key", "x"),
            Err(InstanceEditError::InvalidArgument(_))
        ));
    }
}