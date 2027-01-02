//! FOMOD 安装引导的**数据模型规划**（S1 仅模型与路径安全校验）。
//!
//! XML 解析、ZIP 读取与实际安装执行落在 S6；`mossc-core` 零外部依赖，本模块不进行任何 IO。
//! 模型对齐 FOMOD `ModuleConfig.xml` 常见结构：
//! `ModuleConfig` → `moduleName` / `moduleImage` / `moduleDependencies` /
//! `requiredInstallFiles` / `installSteps`（`InstallStep` → `Group` → `Plugin` →
//! `TypeDescriptor` + `conditionFlags` + `files`）/ `conditionalFileInstalls`。

use std::fmt;

/// FOMOD 安装路径校验错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FomodPathError {
    Empty,
    AbsolutePath(String),
    DrivePrefix(String),
    ParentTraversal(String),
    ControlChar(String),
}

impl fmt::Display for FomodPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FomodPathError::Empty => write!(f, "路径为空"),
            FomodPathError::AbsolutePath(p) => write!(f, "不允许绝对路径：{p:?}"),
            FomodPathError::DrivePrefix(p) => write!(f, "不允许盘符路径：{p:?}"),
            FomodPathError::ParentTraversal(p) => write!(f, "不允许路径穿越（..）：{p:?}"),
            FomodPathError::ControlChar(p) => write!(f, "路径包含控制字符：{p:?}"),
        }
    }
}

impl std::error::Error for FomodPathError {}

/// 校验 FOMOD 中的相对安装路径（`source` / `destination`）：
/// - 拒绝空串（`allow_empty=false` 时）、绝对路径（`/`、`\` 开头）、盘符（`C:`）、
///   `..` 路径段、控制字符与 NUL；
/// - 同时接受 `/` 与 `\` 分组符；`destination` 允许为空（表示游戏 Data 根）。
pub fn validate_install_path(path: &str, allow_empty: bool) -> Result<(), FomodPathError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return if allow_empty {
            Ok(())
        } else {
            Err(FomodPathError::Empty)
        };
    }
    if trimmed.chars().any(|c| c.is_control() || c == '\0') {
        return Err(FomodPathError::ControlChar(path.to_owned()));
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') || trimmed.starts_with("//") {
        return Err(FomodPathError::AbsolutePath(path.to_owned()));
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
        return Err(FomodPathError::DrivePrefix(path.to_owned()));
    }
    if trimmed.contains(':') {
        // 任何冒号在 Windows 相对路径中都不合法（ADS / 盘符）
        return Err(FomodPathError::DrivePrefix(path.to_owned()));
    }
    for seg in trimmed.split(['/', '\\']) {
        if seg == ".." {
            return Err(FomodPathError::ParentTraversal(path.to_owned()));
        }
        // 跳过空段（连续分组符）与当前目录 `.`
    }
    Ok(())
}

/// 安装条目：文件或整个文件夹。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallFile {
    /// 安装包内相对路径。
    pub source: String,
    /// 相对游戏 Data 的目标路径（空串表示 Data 根）。
    pub destination: String,
    /// `true` = `<folder>`，`false` = `<file>`。
    pub is_folder: bool,
    /// `<file>/<folder alwaysInstall="true">`：无论选项是否选中都安装。
    pub always_install: bool,
    /// `<file>/<folder installIfUsable="true">`：所在选项不是 `NotUsable` 时安装。
    pub install_if_usable: bool,
}

impl InstallFile {
    pub fn file(source: &str, destination: &str) -> Self {
        Self {
            source: source.to_owned(),
            destination: destination.to_owned(),
            is_folder: false,
            always_install: false,
            install_if_usable: false,
        }
    }

    pub fn folder(source: &str, destination: &str) -> Self {
        Self {
            source: source.to_owned(),
            destination: destination.to_owned(),
            is_folder: true,
            always_install: false,
            install_if_usable: false,
        }
    }

    /// 校验源路径与目标路径。
    pub fn validate(&self) -> Result<(), FomodPathError> {
        validate_install_path(&self.source, false)?;
        validate_install_path(&self.destination, true)?;
        Ok(())
    }
}

/// 逻辑依赖运算符。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyOperator {
    And,
    Or,
}

/// 文件状态依赖的期望状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Active,
    Inactive,
    Missing,
}

impl FileState {
    /// 从 `ModuleConfig.xml` 的 `state` 属性解析。
    pub fn from_xml_name(s: &str) -> Option<Self> {
        match s.trim() {
            "Active" => Some(FileState::Active),
            "Inactive" => Some(FileState::Inactive),
            "Missing" => Some(FileState::Missing),
            _ => None,
        }
    }
}

/// 依赖节点。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dependency {
    /// 复合依赖（`<dependencies>` 的 `operator` 属性，默认 And）。
    Composite {
        operator: DependencyOperator,
        children: Vec<Dependency>,
    },
    /// `<fileDependency state="...">path</fileDependency>`。
    File { path: String, state: FileState },
    /// `<flagDependency flag="..." value="..."/>`。
    Flag { flag: String, value: String },
}

impl Dependency {
    pub fn file(path: &str, state: FileState) -> Self {
        Dependency::File { path: path.to_owned(), state }
    }

    pub fn flag(flag: &str, value: &str) -> Self {
        Dependency::Flag { flag: flag.to_owned(), value: value.to_owned() }
    }

    pub fn and(children: Vec<Dependency>) -> Self {
        Dependency::Composite { operator: DependencyOperator::And, children }
    }

    pub fn or(children: Vec<Dependency>) -> Self {
        Dependency::Composite { operator: DependencyOperator::Or, children }
    }

    /// 没有任何子节点的复合依赖视为「无依赖」。
    pub fn is_empty(&self) -> bool {
        match self {
            Dependency::Composite { children, .. } => children.iter().all(|c| c.is_empty()),
            _ => false,
        }
    }

    /// 收集依赖引用到的所有文件路径（`fileDependency`）。
    pub fn referenced_files(&self, out: &mut Vec<String>) {
        match self {
            Dependency::Composite { children, .. } => {
                for c in children {
                    c.referenced_files(out);
                }
            }
            Dependency::File { path, .. } => out.push(path.clone()),
            Dependency::Flag { .. } => {}
        }
    }

    /// 收集依赖引用到的所有 `(flag, value)`。
    pub fn referenced_flags(&self, out: &mut Vec<(String, String)>) {
        match self {
            Dependency::Composite { children, .. } => {
                for c in children {
                    c.referenced_flags(out);
                }
            }
            Dependency::File { .. } => {}
            Dependency::Flag { flag, value } => out.push((flag.clone(), value.clone())),
        }
    }

    /// 校验依赖中文件路径安全。
    pub fn validate(&self) -> Result<(), FomodPathError> {
        match self {
            Dependency::Composite { children, .. } => {
                for c in children {
                    c.validate()?;
                }
                Ok(())
            }
            Dependency::File { path, .. } => validate_install_path(path, false),
            Dependency::Flag { .. } => Ok(()),
        }
    }
}

/// 插件类型（`<typeDescriptor><type name="..."/>`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginType {
    Required,
    Optional,
    Recommended,
    NotUsable,
    CouldBeUsable,
}

impl PluginType {
    pub fn from_xml_name(s: &str) -> Option<Self> {
        match s.trim() {
            "Required" => Some(PluginType::Required),
            "Optional" => Some(PluginType::Optional),
            "Recommended" => Some(PluginType::Recommended),
            "NotUsable" => Some(PluginType::NotUsable),
            "CouldBeUsable" => Some(PluginType::CouldBeUsable),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PluginType::Required => "Required",
            PluginType::Optional => "Optional",
            PluginType::Recommended => "Recommended",
            PluginType::NotUsable => "NotUsable",
            PluginType::CouldBeUsable => "CouldBeUsable",
        }
    }
}

/// `dependencyType` 中的条件模式：依赖满足时把选项类型解析为 `kind`（按文档顺序取首个匹配）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypePattern {
    pub kind: PluginType,
    pub dependency: Dependency,
}

/// 插件类型描述。`kind` 为默认类型（`<type>` 或 `<dependencyType><defaultType>`），
/// `patterns` 为 `dependencyType/patterns/pattern` 条件类型，选中/可用判定时优先取首个满足的 pattern。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDescriptor {
    pub kind: PluginType,
    /// 使该类型生效的依赖（可选）。
    pub dependency: Option<Dependency>,
    pub patterns: Vec<TypePattern>,
}

impl TypeDescriptor {
    pub fn new(kind: PluginType) -> Self {
        Self {
            kind,
            dependency: None,
            patterns: Vec::new(),
        }
    }

    pub fn with_dependency(kind: PluginType, dependency: Dependency) -> Self {
        Self {
            kind,
            dependency: Some(dependency),
            patterns: Vec::new(),
        }
    }
}

/// 步骤内选择组的行为类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupType {
    SelectExactlyOne,
    SelectAtMostOne,
    SelectAtLeastOne,
    SelectAll,
    SelectAny,
}

impl GroupType {
    pub fn from_xml_name(s: &str) -> Option<Self> {
        match s.trim() {
            "SelectExactlyOne" => Some(GroupType::SelectExactlyOne),
            "SelectAtMostOne" => Some(GroupType::SelectAtMostOne),
            "SelectAtLeastOne" => Some(GroupType::SelectAtLeastOne),
            "SelectAll" => Some(GroupType::SelectAll),
            "SelectAny" => Some(GroupType::SelectAny),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GroupType::SelectExactlyOne => "SelectExactlyOne",
            GroupType::SelectAtMostOne => "SelectAtMostOne",
            GroupType::SelectAtLeastOne => "SelectAtLeastOne",
            GroupType::SelectAll => "SelectAll",
            GroupType::SelectAny => "SelectAny",
        }
    }
}

/// 组内一个可选项（`<plugin>`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    pub description: String,
    /// 说明图片相对路径（可选）。
    pub image: Option<String>,
    /// 选中后设置的 condition flags。
    pub condition_flags: Vec<(String, String)>,
    /// 类型描述（默认 Optional）。
    pub type_descriptor: TypeDescriptor,
    /// 选中后安装的文件。
    pub files: Vec<InstallFile>,
}

impl Plugin {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            description: String::new(),
            image: None,
            condition_flags: Vec::new(),
            type_descriptor: TypeDescriptor::new(PluginType::Optional),
            files: Vec::new(),
        }
    }
}

/// 选择组（`<group>`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub group_type: GroupType,
    pub plugins: Vec<Plugin>,
}

impl Group {
    pub fn new(name: &str, group_type: GroupType) -> Self {
        Self { name: name.to_owned(), group_type, plugins: Vec::new() }
    }
}

/// 安装步骤（`<installStep>`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallStep {
    pub name: String,
    /// 可见性依赖（`<visible>`，可选）。
    pub visible: Option<Dependency>,
    pub groups: Vec<Group>,
}

impl InstallStep {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_owned(), visible: None, groups: Vec::new() }
    }
}

/// 条件安装类型（`conditionalFileInstalls` 下的 `<patterns><pattern>`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallType {
    /// 条件满足时安装的文件。
    pub files: Vec<InstallFile>,
    /// 触发条件（可选）。
    pub condition: Option<Dependency>,
}

impl InstallType {
    pub fn new(files: Vec<InstallFile>, condition: Option<Dependency>) -> Self {
        Self { files, condition }
    }
}

/// FOMOD `ModuleConfig` 根模型。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleConfig {
    pub module_name: String,
    pub module_image: Option<String>,
    pub module_dependencies: Option<Dependency>,
    pub required_install_files: Vec<InstallFile>,
    pub install_steps: Vec<InstallStep>,
    pub conditional_file_installs: Vec<InstallType>,
}

/// 模型校验错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FomodValidationError {
    EmptyModuleName,
    EmptyStepName(usize),
    EmptyPluginName { step: usize, group: usize, plugin: usize },
    EmptyGroupName { step: usize, group: usize },
    BadPath { context: String, error: FomodPathError },
    BadDependency { context: String, error: FomodPathError },
}

impl fmt::Display for FomodValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FomodValidationError::EmptyModuleName => write!(f, "FOMOD moduleName 不能为空"),
            FomodValidationError::EmptyStepName(i) => write!(f, "第 {} 个安装步骤缺少名称", i + 1),
            FomodValidationError::EmptyGroupName { step, group } => {
                write!(f, "步骤 {} 的第 {} 个选择组缺少名称", step + 1, group + 1)
            }
            FomodValidationError::EmptyPluginName { step, group, plugin } => {
                write!(f, "步骤 {} 组 {} 的第 {} 个选项缺少名称", step + 1, group + 1, plugin + 1)
            }
            FomodValidationError::BadPath { context, error } => {
                write!(f, "{context}：{error}")
            }
            FomodValidationError::BadDependency { context, error } => {
                write!(f, "{context} 依赖路径无效：{error}")
            }
        }
    }
}

impl std::error::Error for FomodValidationError {}

impl ModuleConfig {
    pub fn new(module_name: &str) -> Self {
        Self {
            module_name: module_name.to_owned(),
            ..Default::default()
        }
    }

    /// 校验模型完整性与所有安装路径安全（拒绝路径穿越/绝对路径）。
    pub fn validate(&self) -> Result<(), FomodValidationError> {
        if self.module_name.trim().is_empty() {
            return Err(FomodValidationError::EmptyModuleName);
        }
        if let Some(img) = &self.module_image {
            if !img.trim().is_empty() {
                validate_install_path(img, false).map_err(|error| FomodValidationError::BadPath {
                    context: "moduleImage".to_owned(),
                    error,
                })?;
            }
        }
        if let Some(dep) = &self.module_dependencies {
            dep.validate().map_err(|error| FomodValidationError::BadDependency {
                context: "moduleDependencies".to_owned(),
                error,
            })?;
        }
        for (i, f) in self.required_install_files.iter().enumerate() {
            f.validate().map_err(|error| FomodValidationError::BadPath {
                context: format!("requiredInstallFiles[{i}]"),
                error,
            })?;
        }
        for (si, step) in self.install_steps.iter().enumerate() {
            if step.name.trim().is_empty() {
                return Err(FomodValidationError::EmptyStepName(si));
            }
            if let Some(vis) = &step.visible {
                vis.validate().map_err(|error| FomodValidationError::BadDependency {
                    context: format!("installSteps[{si}].visible"),
                    error,
                })?;
            }
            for (gi, group) in step.groups.iter().enumerate() {
                if group.name.trim().is_empty() {
                    return Err(FomodValidationError::EmptyGroupName { step: si, group: gi });
                }
                for (pi, plugin) in group.plugins.iter().enumerate() {
                    if plugin.name.trim().is_empty() {
                        return Err(FomodValidationError::EmptyPluginName {
                            step: si,
                            group: gi,
                            plugin: pi,
                        });
                    }
                    if let Some(img) = &plugin.image {
                        if !img.trim().is_empty() {
                            validate_install_path(img, false).map_err(|error| {
                                FomodValidationError::BadPath {
                                    context: format!("installSteps[{si}].groups[{gi}].plugins[{pi}].image"),
                                    error,
                                }
                            })?;
                        }
                    }
                    if let Some(dep) = &plugin.type_descriptor.dependency {
                        dep.validate().map_err(|error| FomodValidationError::BadDependency {
                            context: format!(
                                "installSteps[{si}].groups[{gi}].plugins[{pi}].typeDescriptor"
                            ),
                            error,
                        })?;
                    }
                    for (fi, f) in plugin.files.iter().enumerate() {
                        f.validate().map_err(|error| FomodValidationError::BadPath {
                            context: format!(
                                "installSteps[{si}].groups[{gi}].plugins[{pi}].files[{fi}]"
                            ),
                            error,
                        })?;
                    }
                }
            }
        }
        for (ci, cond) in self.conditional_file_installs.iter().enumerate() {
            if let Some(dep) = &cond.condition {
                dep.validate().map_err(|error| FomodValidationError::BadDependency {
                    context: format!("conditionalFileInstalls[{ci}].condition"),
                    error,
                })?;
            }
            for (fi, f) in cond.files.iter().enumerate() {
                f.validate().map_err(|error| FomodValidationError::BadPath {
                    context: format!("conditionalFileInstalls[{ci}].files[{fi}]"),
                    error,
                })?;
            }
        }
        Ok(())
    }

    /// 所有可选插件中引用的 condition flags 名称（去重，按出现顺序）。
    pub fn declared_flags(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for step in &self.install_steps {
            for group in &step.groups {
                for plugin in &group.plugins {
                    for (flag, _) in &plugin.condition_flags {
                        if !out.contains(flag) {
                            out.push(flag.clone());
                        }
                    }
                }
            }
        }
        out
    }

    /// 模型里所有被引用到的 `(flag, value)`（来自各类依赖）。
    pub fn referenced_flags(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(d) = &self.module_dependencies {
            d.referenced_flags(&mut out);
        }
        for step in &self.install_steps {
            if let Some(d) = &step.visible {
                d.referenced_flags(&mut out);
            }
            for group in &step.groups {
                for plugin in &group.plugins {
                    if let Some(d) = &plugin.type_descriptor.dependency {
                        d.referenced_flags(&mut out);
                    }
                }
            }
        }
        for c in &self.conditional_file_installs {
            if let Some(d) = &c.condition {
                d.referenced_flags(&mut out);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_install_path_accepts_normal_relative_paths() {
        for ok in [
            "textures/armor.dds",
            "meshes\\armor\\a.nif",
            "SKSE/Plugins/x.dll",
            "中文/路径 含空格/文件.txt",
            "./scripts/a.pex",
            "a//b.txt",
        ] {
            assert!(validate_install_path(ok, false).is_ok(), "应合法：{ok}");
        }
        assert!(validate_install_path("", true).is_ok());
    }

    #[test]
    fn validate_install_path_rejects_empty_absolute_drive_and_traversal() {
        assert_eq!(validate_install_path("", false), Err(FomodPathError::Empty));
        assert!(matches!(validate_install_path("/etc/passwd", false), Err(FomodPathError::AbsolutePath(_))));
        assert!(matches!(validate_install_path("\\\\server\\share", false), Err(FomodPathError::AbsolutePath(_))));
        assert!(matches!(validate_install_path("C:/Windows/x", false), Err(FomodPathError::DrivePrefix(_))));
        assert!(matches!(validate_install_path("file.txt:ads", false), Err(FomodPathError::DrivePrefix(_))));
        assert!(matches!(validate_install_path("../evil.txt", false), Err(FomodPathError::ParentTraversal(_))));
        assert!(matches!(validate_install_path("a/../../evil", false), Err(FomodPathError::ParentTraversal(_))));
        assert!(matches!(validate_install_path("a/b/..", false), Err(FomodPathError::ParentTraversal(_))));
        assert!(matches!(validate_install_path("a\nb", false), Err(FomodPathError::ControlChar(_))));
        // 消息为中文
        assert!(validate_install_path("..", false).unwrap_err().to_string().contains("路径穿越"));
    }

    #[test]
    fn install_file_constructors_validate_source_and_destination() {
        let f = InstallFile::file("dist/Mod.esp", "Mod.esp");
        assert!(!f.is_folder);
        assert!(f.validate().is_ok());
        let d = InstallFile::folder("OptionA", "");
        assert!(d.is_folder);
        assert!(d.validate().is_ok(), "destination 允许为空（Data 根）");
        assert!(matches!(
            InstallFile::file("../x.esp", "x.esp").validate(),
            Err(FomodPathError::ParentTraversal(_))
        ));
        assert!(matches!(
            InstallFile::file("x.esp", "../../escape").validate(),
            Err(FomodPathError::ParentTraversal(_))
        ));
    }

    #[test]
    fn xml_name_parsers_cover_all_enum_values_and_reject_garbage() {
        assert_eq!(PluginType::from_xml_name("Required"), Some(PluginType::Required));
        assert_eq!(PluginType::from_xml_name("Optional"), Some(PluginType::Optional));
        assert_eq!(PluginType::from_xml_name("Recommended"), Some(PluginType::Recommended));
        assert_eq!(PluginType::from_xml_name("NotUsable"), Some(PluginType::NotUsable));
        assert_eq!(PluginType::from_xml_name("CouldBeUsable"), Some(PluginType::CouldBeUsable));
        assert_eq!(PluginType::from_xml_name("Bogus"), None);
        assert_eq!(PluginType::NotUsable.as_str(), "NotUsable");
        assert_eq!(GroupType::from_xml_name("SelectExactlyOne"), Some(GroupType::SelectExactlyOne));
        assert_eq!(GroupType::from_xml_name("SelectAtMostOne"), Some(GroupType::SelectAtMostOne));
        assert_eq!(GroupType::from_xml_name("SelectAtLeastOne"), Some(GroupType::SelectAtLeastOne));
        assert_eq!(GroupType::from_xml_name("SelectAll"), Some(GroupType::SelectAll));
        assert_eq!(GroupType::from_xml_name("SelectAny"), Some(GroupType::SelectAny));
        assert_eq!(GroupType::from_xml_name("Whatever"), None);
        assert_eq!(GroupType::SelectAny.as_str(), "SelectAny");
        assert_eq!(FileState::from_xml_name("Active"), Some(FileState::Active));
        assert_eq!(FileState::from_xml_name("Inactive"), Some(FileState::Inactive));
        assert_eq!(FileState::from_xml_name("Missing"), Some(FileState::Missing));
        assert_eq!(FileState::from_xml_name("Other"), None);
    }

    #[test]
    fn dependency_helpers_collect_references_and_detect_emptiness() {
        let dep = Dependency::and(vec![
            Dependency::file("Data/a.esp", FileState::Active),
            Dependency::or(vec![
                Dependency::flag("opt", "1"),
                Dependency::file("b.esp", FileState::Missing),
            ]),
        ]);
        assert!(!dep.is_empty());
        let mut files = Vec::new();
        dep.referenced_files(&mut files);
        assert_eq!(files, vec!["Data/a.esp".to_owned(), "b.esp".to_owned()]);
        let mut flags = Vec::new();
        dep.referenced_flags(&mut flags);
        assert_eq!(flags, vec![("opt".to_owned(), "1".to_owned())]);
        assert!(dep.validate().is_ok());
        assert!(Dependency::and(vec![]).is_empty());
        assert!(Dependency::or(vec![Dependency::and(vec![])]).is_empty());
        assert!(!Dependency::flag("f", "v").is_empty());

        let bad = Dependency::file("../evil.esp", FileState::Active);
        assert!(matches!(bad.validate(), Err(FomodPathError::ParentTraversal(_))));
    }

    #[test]
    fn sample_module_config_validates_and_exposes_flags() {
        let mut cfg = ModuleConfig::new("示例安装包");
        cfg.module_image = Some("fomod/info.png".to_owned());
        cfg.module_dependencies = Some(Dependency::file("Data/Skyrim.esm", FileState::Active));
        cfg.required_install_files.push(InstallFile::file("core/Base.esp", "Base.esp"));
        cfg.required_install_files.push(InstallFile::folder("core/Scripts", "Scripts"));

        let mut step = InstallStep::new("选择变体");
        step.visible = Some(Dependency::file("fomod/flag.txt", FileState::Active));
        let mut group = Group::new("材质", GroupType::SelectExactlyOne);
        let mut p1 = Plugin::new("高清");
        p1.description = "4K 材质".to_owned();
        p1.image = Some("fomod/hd.png".to_owned());
        p1.type_descriptor = TypeDescriptor::with_dependency(
            PluginType::Recommended,
            Dependency::flag("hires", "1"),
        );
        p1.condition_flags.push(("hires".to_owned(), "1".to_owned()));
        p1.files.push(InstallFile::folder("textures_hd", "textures"));
        let mut p2 = Plugin::new("原版");
        p2.type_descriptor = TypeDescriptor::new(PluginType::Optional);
        p2.condition_flags.push(("hires".to_owned(), "0".to_owned()));
        group.plugins.push(p1);
        group.plugins.push(p2);
        step.groups.push(group);
        cfg.install_steps.push(step);
        cfg.conditional_file_installs.push(InstallType::new(
            vec![InstallFile::file("patch/hires.esp", "hires.esp")],
            Some(Dependency::flag("hires", "1")),
        ));

        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.declared_flags(), vec!["hires".to_owned()]);
        let refs = cfg.referenced_flags();
        assert_eq!(
            refs,
            vec![
                ("hires".to_owned(), "1".to_owned()),
                ("hires".to_owned(), "1".to_owned())
            ]
        );
    }

    #[test]
    fn validation_rejects_empty_names() {
        let mut cfg = ModuleConfig::new("  ");
        assert_eq!(cfg.validate(), Err(FomodValidationError::EmptyModuleName));
        cfg.module_name = "ok".to_owned();
        cfg.install_steps.push(InstallStep::new(""));
        assert_eq!(cfg.validate(), Err(FomodValidationError::EmptyStepName(0)));
        cfg.install_steps[0].name = "step".to_owned();
        cfg.install_steps[0].groups.push(Group::new("", GroupType::SelectAny));
        assert!(matches!(cfg.validate(), Err(FomodValidationError::EmptyGroupName { step: 0, group: 0 })));
        cfg.install_steps[0].groups[0].name = "g".to_owned();
        cfg.install_steps[0].groups[0].plugins.push(Plugin::new(""));
        assert!(matches!(
            cfg.validate(),
            Err(FomodValidationError::EmptyPluginName { step: 0, group: 0, plugin: 0 })
        ));
    }

    #[test]
    fn validation_rejects_traversal_in_every_location_with_chinese_context() {
        let mut base = ModuleConfig::new("ok");
        // requiredInstallFiles
        let mut a = base.clone();
        a.required_install_files.push(InstallFile::file("../escape.esp", "escape.esp"));
        let err = a.validate().unwrap_err();
        assert!(err.to_string().contains("requiredInstallFiles[0]"));
        assert!(err.to_string().contains("路径穿越"));

        // plugin files destination
        let mut b = base.clone();
        let mut g = Group::new("G", GroupType::SelectExactlyOne);
        let mut p = Plugin::new("P");
        p.files.push(InstallFile::file("ok.esp", "../outside.esp"));
        g.plugins.push(p);
        let mut step = InstallStep::new("S");
        step.groups.push(g);
        b.install_steps.push(step);
        let err_b = b.validate().unwrap_err();
        assert!(err_b.to_string().contains("installSteps[0].groups[0].plugins[0].files[0]"));

        // conditional install and dependency
        base.conditional_file_installs.push(InstallType::new(
            vec![InstallFile::file("C:/abs.esp", "abs.esp")],
            None,
        ));
        assert!(matches!(base.validate(), Err(FomodValidationError::BadPath { .. })));
        let mut dep_bad = ModuleConfig::new("ok");
        dep_bad.module_dependencies = Some(Dependency::file("/absolute", FileState::Active));
        assert!(matches!(dep_bad.validate(), Err(FomodValidationError::BadDependency { .. })));
    }

    #[test]
    fn default_module_config_and_type_descriptor_defaults() {
        let cfg = ModuleConfig::default();
        assert!(cfg.module_name.is_empty());
        assert!(cfg.install_steps.is_empty());
        assert!(cfg.conditional_file_installs.is_empty());
        let p = Plugin::new("P");
        assert_eq!(p.type_descriptor.kind, PluginType::Optional);
        assert!(p.type_descriptor.dependency.is_none());
        assert!(p.files.is_empty());
        assert_eq!(TypeDescriptor::new(PluginType::Required).kind, PluginType::Required);
    }
}