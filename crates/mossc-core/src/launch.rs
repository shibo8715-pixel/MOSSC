//! 启动计划（USVFS 映射干跑）：纯数据计算，**不启动任何进程、不写任何文件**。
//!
//! 映射顺序（主文档 4.4）：
//! 1. 启用普通模组，按 modlist 优先级从低到高，映射到 `<游戏根>/Data`，flags = `RECURSIVE`(8)；
//! 2. Overwrite 目录 → `<游戏根>/Data`，flags = `CREATETARGET|RECURSIVE`(12)；
//! 3. `custom_overwrites` 指定的输出模组目录 → `<游戏根>/Data`，flags = 12（追加在末尾，保证覆盖普通映射）；
//! 4. `profile\documents` → `文档\My Games\Skyrim Special Edition`，flags = 12（始终映射；直接目录接管游戏文档）；
//! 5. `profile\saves` → `文档\My Games\Skyrim Special Edition\Saves`，flags = 12（后提交以覆盖父目录中的 Saves 节点，始终映射，禁止回退写入 C 盘）；
//! 5.1. `profile\localdata` → `%LOCALAPPDATA%\Skyrim Special Edition`，flags = 12（整目录映射，防止在 C 盘创建其他文件）；
//! 6. 文件映射：`plugins.txt`、`loadorder.txt` → `%LOCALAPPDATA%\Skyrim Special Edition\`；
//!    `instance/<实例>/game-config/` 下的 `Skyrim.ini`、`SkyrimPrefs.ini`、`SkyrimCustom.ini` → `文档\My Games\Skyrim Special Edition\`（flags = 0）。

use std::fmt;
use std::path::Path;

use crate::instance::{ExecutableEntry, normalize_windows_path_str};
use crate::modlist::ModList;
use crate::profile::ProfileSettings;

/// USVFS 映射标志：递归。
pub const MAPPING_FLAG_RECURSIVE: u32 = 8;
/// USVFS 映射标志：目标不存在时创建。
pub const MAPPING_FLAG_CREATE_TARGET: u32 = 4;
/// `CREATETARGET | RECURSIVE`。
pub const MAPPING_FLAG_CREATE_TARGET_RECURSIVE: u32 = MAPPING_FLAG_CREATE_TARGET | MAPPING_FLAG_RECURSIVE;

/// 游戏根下映射目标目录名。
pub const GAME_DATA_DIR_NAME: &str = "Data";
/// 需要映射进游戏目录的 ini 文件名。
pub const SYRIM_INI_FILES: [&str; 3] = ["Skyrim.ini", "SkyrimPrefs.ini", "SkyrimCustom.ini"];
/// 需要映射到 `%LOCALAPPDATA%` 的 profile 文件。
pub const PROFILE_LOCAL_APP_FILES: [&str; 2] = ["plugins.txt", "loadorder.txt"];

/// 映射来源类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MappingOrigin {
    Mod,
    Overwrite,
    CustomOverwrite,
    LocalSaves,
    ProfileDocuments,
    ProfileLocalAppData,
    ProfileFile,
    GameIni,
}

impl MappingOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            MappingOrigin::Mod => "mod",
            MappingOrigin::Overwrite => "overwrite",
            MappingOrigin::CustomOverwrite => "custom-overwrite",
            MappingOrigin::LocalSaves => "local-saves",
            MappingOrigin::ProfileDocuments => "profile-documents",
            MappingOrigin::ProfileLocalAppData => "profile-local-appdata",
            MappingOrigin::ProfileFile => "profile-file",
            MappingOrigin::GameIni => "game-ini",
        }
    }
}

/// 目录映射。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirMapping {
    /// 源目录（正斜杠，Windows 路径）。
    pub source: String,
    /// 目标目录（正斜杠的绝对路径；模组统一落到 `<game_root>/Data`）。
    pub destination: String,
    /// USVFS 标志位。
    pub flags: u32,
    /// 来源类别。
    pub origin: MappingOrigin,
    /// 模组目录名（仅 `Mod` / `CustomOverwrite`）。
    pub mod_name: Option<String>,
}

/// 文件映射。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMapping {
    pub source: String,
    pub destination: String,
    pub flags: u32,
    pub origin: MappingOrigin,
}

/// 一次启动的完整映射计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub executable_title: String,
    /// 可执行文件路径（正斜杠）。
    pub executable_binary: String,
    pub working_directory: String,
    pub arguments: String,
    /// 游戏根目录（StockGame，正斜杠）。
    pub game_root: String,
    pub dir_mappings: Vec<DirMapping>,
    pub file_mappings: Vec<FileMapping>,
}

/// 构建启动计划所需的路径上下文（全部为 Windows 正斜杠绝对路径）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchContext {
    /// `...\Mod\mods`。
    pub mods_dir: String,
    /// `...\MOSSC\overwrite`。
    pub overwrite_dir: String,
    /// `...\MOSSC\profiles\<profile>`。
    pub profile_dir: String,
    /// 实例级游戏配置目录 `...\instance\<实例>\game-config`。
    pub game_config_dir: String,
    /// 游戏根（StockGame，含 `Data` 与 `Skyrim.ccc`）。
    pub game_dir: String,
    /// `%LOCALAPPDATA%`。
    pub local_appdata_dir: String,
    /// 文档目录（`文档` 可能被 OneDrive 重定向，由调用方给出真实路径）。
    pub documents_dir: String,
}

impl LaunchContext {
    /// `<game_dir>/Data`。
    pub fn game_data_dir(&self) -> String {
        join(&self.game_dir, GAME_DATA_DIR_NAME)
    }

    /// `文档\My Games\Skyrim Special Edition`。
    pub fn my_games_dir(&self) -> String {
        join(&join(&self.documents_dir, "My Games"), "Skyrim Special Edition")
    }

    /// `文档\My Games\Skyrim Special Edition\Saves`。
    pub fn saves_dir(&self) -> String {
        join(&self.my_games_dir(), "Saves")
    }

    /// `%LOCALAPPDATA%\Skyrim Special Edition`。
    pub fn local_app_skyrim_dir(&self) -> String {
        join(&self.local_appdata_dir, "Skyrim Special Edition")
    }

    /// 某模组目录 `<mods_dir>/<name>`。
    pub fn mod_dir(&self, name: &str) -> String {
        join(&self.mods_dir, name)
    }

    /// 某 profile 文件 `<profile_dir>/<file>`。
    pub fn profile_file(&self, file: &str) -> String {
        join(&self.profile_dir, file)
    }

    /// 实例级游戏 INI `<game_config_dir>/<file>`。
    pub fn game_config_file(&self, file: &str) -> String {
        join(&self.game_config_dir, file)
    }
}

/// 路径拼接（保持正斜杠并归一化）。
fn join(base: &str, rel: &str) -> String {
    let b = normalize_windows_path_str(base);
    let r = normalize_windows_path_str(rel);
    if r.is_empty() {
        b
    } else if b.ends_with('/') {
        format!("{b}{r}")
    } else {
        format!("{b}/{r}")
    }
}

/// Skyrim SE 游戏根下参与模组部署的目录（绝对正斜杠路径）。
/// 当前所有模组/Overwrite/自定义输出都映射到游戏根的 `Data`。
pub fn skyrim_game_dirs(game_root: &str) -> Vec<String> {
    vec![join(game_root, GAME_DATA_DIR_NAME)]
}

/// 某程序标题是否有自定义输出模组（来自 profile `settings.ini` 的 `[custom_overwrites]`）。
pub fn custom_overwrite_for(settings: &ProfileSettings, title: &str) -> Option<String> {
    settings.custom_overwrites.get(title).cloned()
}

/// 构建启动计划（干跑）。
///
/// - 不检查磁盘存在性（由 [`validate`] 与调用方负责）；
/// - 不启动进程、不写文件；
/// - `profile_saves` 为是否启用本地存档映射（来自 profile `settings.ini` 的 `LocalSaves`，缺省 true）。
pub fn build_launch_plan(
    ctx: &LaunchContext,
    modlist: &ModList,
    settings: &ProfileSettings,
    executable: &ExecutableEntry,
) -> LaunchPlan {
    let game_data = ctx.game_data_dir();
    let mut dir_mappings: Vec<DirMapping> = Vec::new();

    // 1) 启用普通模组：低 → 高
    for name in modlist.enabled_mods_low_to_high() {
        dir_mappings.push(DirMapping {
            source: ctx.mod_dir(&name),
            destination: game_data.clone(),
            flags: MAPPING_FLAG_RECURSIVE,
            origin: MappingOrigin::Mod,
            mod_name: Some(name),
        });
    }

    // 2) Overwrite
    dir_mappings.push(DirMapping {
        source: normalize_windows_path_str(&ctx.overwrite_dir),
        destination: game_data.clone(),
        flags: MAPPING_FLAG_CREATE_TARGET_RECURSIVE,
        origin: MappingOrigin::Overwrite,
        mod_name: Some(crate::modlist::OVERWRITE_NAME.to_owned()),
    });

    // 3) 当前程序标题对应的 custom_overwrites 输出模组（追加在普通模组映射之后，保证覆盖）
    if let Some(mod_name) = custom_overwrite_for(settings, &executable.title) {
        dir_mappings.push(DirMapping {
            source: ctx.mod_dir(&mod_name),
            destination: game_data.clone(),
            flags: MAPPING_FLAG_CREATE_TARGET_RECURSIVE,
            origin: MappingOrigin::CustomOverwrite,
            mod_name: Some(mod_name),
        });
    }

    // 强制把游戏写入收拢到管理器数据目录，始终映射本地存档与游戏文档目录；
    // 关闭 LocalSaves/LocalSettings 不再允许游戏回退写入 C 盘。
    // 先提交较宽的 `profile/documents` → `My Games\Skyrim Special Edition` 映射，再提交换
    // 更具体的 `profile/saves` → `...\Saves`：USVFS 按目录节点覆盖，后提交的子目录映射
    // 必须覆盖父目录递归扫描可能带出的 Saves 节点，保证存档始终读写 profile/saves。
    //
    // 4) 其他游戏文档（存档与 INI 之外：SKSE 日志、Photos、__MO_Saves 等）
    dir_mappings.push(DirMapping {
        source: join(&ctx.profile_dir, "documents"),
        destination: ctx.my_games_dir(),
        flags: MAPPING_FLAG_CREATE_TARGET_RECURSIVE,
        origin: MappingOrigin::ProfileDocuments,
        mod_name: None,
    });
    // 5) 本地存档（后提交，覆盖父目录映射中的同名 Saves 节点）
    dir_mappings.push(DirMapping {
        source: join(&ctx.profile_dir, "saves"),
        destination: ctx.saves_dir(),
        flags: MAPPING_FLAG_CREATE_TARGET_RECURSIVE,
        origin: MappingOrigin::LocalSaves,
        mod_name: None,
    });

    // 5.1) 整个 LOCALAPPDATA\Skyrim Special Edition 目录映射到档案本地数据目录，
    // 防止游戏在 C 盘创建 plugins.txt/loadorder.txt 之外的其他文件。
    dir_mappings.push(DirMapping {
        source: join(&ctx.profile_dir, "localdata"),
        destination: ctx.local_app_skyrim_dir(),
        flags: MAPPING_FLAG_CREATE_TARGET_RECURSIVE,
        origin: MappingOrigin::ProfileLocalAppData,
        mod_name: None,
    });

    // 6) 文件映射
    let mut file_mappings: Vec<FileMapping> = Vec::new();
    let local_app = ctx.local_app_skyrim_dir();
    for file in PROFILE_LOCAL_APP_FILES {
        file_mappings.push(FileMapping {
            source: ctx.profile_file(file),
            destination: join(&local_app, file),
            flags: 0,
            origin: MappingOrigin::ProfileFile,
        });
    }
    let my_games = ctx.my_games_dir();
    for file in SYRIM_INI_FILES {
        file_mappings.push(FileMapping {
            source: ctx.game_config_file(file),
            destination: join(&my_games, file),
            flags: 0,
            origin: MappingOrigin::GameIni,
        });
    }

    LaunchPlan {
        executable_title: executable.title.clone(),
        executable_binary: normalize_windows_path_str(&executable.binary),
        working_directory: normalize_windows_path_str(&executable.working_directory),
        arguments: executable.arguments.clone(),
        game_root: normalize_windows_path_str(&ctx.game_dir),
        dir_mappings,
        file_mappings,
    }
}

/// 启动计划结构校验问题（中文说明）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationIssue {
    EmptyExecutable,
    EmptyGameRoot,
    InvalidPath { context: String, path: String, reason: &'static str },
    DuplicateDirMapping { source: String, destination: String },
    OrderViolation { detail: String },
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidationIssue::EmptyExecutable => write!(f, "启动计划缺少可执行程序路径"),
            ValidationIssue::EmptyGameRoot => write!(f, "启动计划缺少游戏根目录"),
            ValidationIssue::InvalidPath { context, path, reason } => {
                write!(f, "{context} 路径无效（{reason}）：{path:?}")
            }
            ValidationIssue::DuplicateDirMapping { source, destination } => {
                write!(f, "目录映射重复：{source} → {destination}")
            }
            ValidationIssue::OrderViolation { detail } => write!(f, "映射顺序违例：{detail}"),
        }
    }
}

impl std::error::Error for ValidationIssue {}

fn check_plan_path(context: &str, path: &str, issues: &mut Vec<ValidationIssue>) {
    if path.is_empty() {
        issues.push(ValidationIssue::InvalidPath {
            context: context.to_owned(),
            path: path.to_owned(),
            reason: "路径为空",
        });
        return;
    }
    if path.contains('\\') {
        issues.push(ValidationIssue::InvalidPath {
            context: context.to_owned(),
            path: path.to_owned(),
            reason: "未归一化为正斜杠",
        });
    }
    if path.chars().any(|c| c.is_control()) || path.contains('\0') {
        issues.push(ValidationIssue::InvalidPath {
            context: context.to_owned(),
            path: path.to_owned(),
            reason: "包含控制字符",
        });
    }
    // 折叠连续斜杠后再检查（UNC 前缀 // 允许保留）
    let collapsed = normalize_windows_path_str(path);
    let body = if let Some(rest) = collapsed.strip_prefix("//") {
        rest
    } else {
        collapsed.as_str()
    };
    if body.split('/').any(|seg| seg == ".." || seg == ".") {
        issues.push(ValidationIssue::InvalidPath {
            context: context.to_owned(),
            path: path.to_owned(),
            reason: "包含 . 或 .. 路径段",
        });
    }
}

/// 校验启动计划的内部一致性（不访问磁盘）：
/// - 可执行路径、游戏根非空；
/// - 所有映射路径为正斜杠归一化路径、无 `..`/`.`/控制字符；
/// - 目录/文件映射不重复；
/// - 来源顺序满足：普通模组（Recursive 8）→ 高优先级层（flags 12）→ 本地存档，且普通模组不能出现在高优先级层之后。
pub fn validate(plan: &LaunchPlan) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    if plan.executable_binary.trim().is_empty() {
        issues.push(ValidationIssue::EmptyExecutable);
    } else {
        check_plan_path("可执行文件", &plan.executable_binary, &mut issues);
    }
    if plan.game_root.trim().is_empty() {
        issues.push(ValidationIssue::EmptyGameRoot);
    } else {
        check_plan_path("游戏根目录", &plan.game_root, &mut issues);
    }
    if !plan.working_directory.is_empty() {
        check_plan_path("工作目录", &plan.working_directory, &mut issues);
    }

    let mut seen: Vec<(String, String, u32)> = Vec::new();
    let mut seen_layers = false;
    for m in &plan.dir_mappings {
        check_plan_path("目录映射源", &m.source, &mut issues);
        check_plan_path("目录映射目标", &m.destination, &mut issues);
        let key = (m.source.to_lowercase(), m.destination.to_lowercase(), m.flags);
        if seen.contains(&key) {
            issues.push(ValidationIssue::DuplicateDirMapping {
                source: m.source.clone(),
                destination: m.destination.clone(),
            });
        } else {
            seen.push(key);
        }
        if m.origin == MappingOrigin::Mod {
            if seen_layers {
                issues.push(ValidationIssue::OrderViolation {
                    detail: format!("普通模组映射“{}”出现在 Overwrite/自定义输出之后", m.mod_name.clone().unwrap_or_default()),
                });
            }
        } else {
            seen_layers = true;
        }
    }
    for f in &plan.file_mappings {
        check_plan_path("文件映射源", &f.source, &mut issues);
        check_plan_path("文件映射目标", &f.destination, &mut issues);
    }
    issues
}

/// 检查映射源/可执行文件在磁盘上是否存在（只读）；返回中文警告列表。
/// 供 `mossc-cli inspect` 等诊断使用，不影响 [`validate`] 的纯结构校验。
pub fn check_sources_on_disk(plan: &LaunchPlan) -> Vec<String> {
    let mut warnings = Vec::new();
    if !plan.executable_binary.is_empty() && !Path::new(&plan.executable_binary).exists() {
        warnings.push(format!("可执行文件不存在：{}", plan.executable_binary));
    }
    let data = join(&plan.game_root, GAME_DATA_DIR_NAME);
    if !plan.game_root.is_empty() && !Path::new(&data).exists() {
        warnings.push(format!("游戏 Data 目录不存在：{data}"));
    }
    for m in &plan.dir_mappings {
        if !Path::new(&m.source).exists() {
            warnings.push(format!(
                "目录映射源不存在（{}）：{}",
                m.origin.as_str(),
                m.source
            ));
        }
    }
    for f in &plan.file_mappings {
        if !Path::new(&f.source).exists() {
            warnings.push(format!("文件映射源不存在：{}", f.source));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modlist::ModList;

    fn ctx() -> LaunchContext {
        LaunchContext {
            mods_dir: r"D:\GameRoot\Mod\mods".to_owned(),
            overwrite_dir: r"D:\GameRoot\MOSSC\overwrite".to_owned(),
            profile_dir: r"D:\GameRoot\MOSSC\profiles\UK".to_owned(),
            game_config_dir: r"D:\GameRoot\MOSSC\instance\SkyrimSE\game-config".to_owned(),
            game_dir: r"D:\GameRoot\StockGame".to_owned(),
            local_appdata_dir: r"C:\Users\u\AppData\Local".to_owned(),
            documents_dir: r"C:\Users\u\Documents".to_owned(),
        }
    }

    fn modlist(names_low_to_high: &[(&str, bool)]) -> ModList {
        // modlist.txt 文件顺序为高→低，所以反向写入
        let mut s = String::from("# This file was automatically generated by Mod Organizer.\r\n");
        for (name, enabled) in names_low_to_high.iter().rev() {
            s.push_str(if *enabled { "+" } else { "-" });
            s.push_str(name);
            s.push_str("\r\n");
        }
        s.push_str("-A_separator\r\n");
        s.push_str("*DLC: Dawnguard\r\n");
        ModList::from_str(&s)
    }

    fn exe(title: &str, binary: &str) -> ExecutableEntry {
        ExecutableEntry {
            id: 1,
            title: title.to_owned(),
            binary: binary.to_owned(),
            arguments: "-a".to_owned(),
            working_directory: r"D:\GameRoot\StockGame".to_owned(),
        }
    }

    fn settings_with_overwrites() -> ProfileSettings {
        let f = crate::profile::ProfileSettingsFile::from_str(
            "[General]\r\nLocalSaves=true\r\nLocalSettings=true\r\n[custom_overwrites]\r\nPandora=T06-Pandora Output\r\n",
        );
        f.settings()
    }

    #[test]
    fn skse_plan_directory_and_file_mapping_counts_and_order() {
        let ml = modlist(&[("ModA", true), ("ModB", false), ("ModC", true)]);
        let plan = build_launch_plan(&ctx(), &ml, &ProfileSettings::default(), &exe("SKSE", r"D:\GameRoot\StockGame\skse64_loader.exe"));
        // 2 个启用模组 + Overwrite + ProfileDocuments + LocalSaves + ProfileLocalAppData
        assert_eq!(plan.dir_mappings.len(), 6);
        assert_eq!(plan.file_mappings.len(), 5);
        let origins: Vec<MappingOrigin> = plan.dir_mappings.iter().map(|m| m.origin).collect();
        assert_eq!(
            origins,
            vec![
                MappingOrigin::Mod,
                MappingOrigin::Mod,
                MappingOrigin::Overwrite,
                MappingOrigin::ProfileDocuments,
                MappingOrigin::LocalSaves,
                MappingOrigin::ProfileLocalAppData
            ]
        );
        // 低→高：ModA 在 ModC 之前
        assert_eq!(plan.dir_mappings[0].mod_name.as_deref(), Some("ModA"));
        assert_eq!(plan.dir_mappings[1].mod_name.as_deref(), Some("ModC"));
        assert_eq!(plan.dir_mappings[0].flags, 8);
        assert_eq!(plan.dir_mappings[1].flags, 8);
        assert_eq!(plan.dir_mappings[2].flags, 12);
        assert_eq!(plan.dir_mappings[3].flags, 12);
        assert_eq!(plan.dir_mappings[0].source, "D:/GameRoot/Mod/mods/ModA");
        assert_eq!(plan.dir_mappings[0].destination, "D:/GameRoot/StockGame/Data");
        assert_eq!(plan.dir_mappings[2].source, "D:/GameRoot/MOSSC/overwrite");
        assert_eq!(plan.dir_mappings[3].source, "D:/GameRoot/MOSSC/profiles/UK/documents");
        assert_eq!(plan.dir_mappings[3].destination, "C:/Users/u/Documents/My Games/Skyrim Special Edition");
        assert_eq!(plan.dir_mappings[3].mod_name, None);
        assert_eq!(plan.dir_mappings[4].source, "D:/GameRoot/MOSSC/profiles/UK/saves");
        assert_eq!(plan.dir_mappings[4].destination, "C:/Users/u/Documents/My Games/Skyrim Special Edition/Saves");
        assert_eq!(plan.dir_mappings[4].flags, 12);
        assert_eq!(plan.dir_mappings[4].mod_name, None);
        assert_eq!(plan.dir_mappings[5].source, "D:/GameRoot/MOSSC/profiles/UK/localdata");
        assert_eq!(plan.dir_mappings[5].destination, "C:/Users/u/AppData/Local/Skyrim Special Edition");
        assert_eq!(plan.dir_mappings[5].origin, MappingOrigin::ProfileLocalAppData);
        assert!(validate(&plan).is_empty(), "{:?}", validate(&plan));
    }

    #[test]
    fn file_mappings_targets_flags_and_order() {
        let plan = build_launch_plan(&ctx(), &modlist(&[]), &ProfileSettings::default(), &exe("SKSE", "F:/g/skse64_loader.exe"));
        let dests: Vec<(&str, &str, u32)> = plan
            .file_mappings
            .iter()
            .map(|f| (f.destination.as_str(), f.origin.as_str(), f.flags))
            .collect();
        assert_eq!(
            dests,
            vec![
                ("C:/Users/u/AppData/Local/Skyrim Special Edition/plugins.txt", "profile-file", 0),
                ("C:/Users/u/AppData/Local/Skyrim Special Edition/loadorder.txt", "profile-file", 0),
                ("C:/Users/u/Documents/My Games/Skyrim Special Edition/Skyrim.ini", "game-ini", 0),
                ("C:/Users/u/Documents/My Games/Skyrim Special Edition/SkyrimPrefs.ini", "game-ini", 0),
                ("C:/Users/u/Documents/My Games/Skyrim Special Edition/SkyrimCustom.ini", "game-ini", 0),
            ]
        );
        assert!(plan.file_mappings[..2]
            .iter()
            .all(|f| f.source.starts_with("D:/GameRoot/MOSSC/profiles/UK/")));
        assert!(plan.file_mappings[2..]
            .iter()
            .all(|f| f.source.starts_with("D:/GameRoot/MOSSC/instance/SkyrimSE/game-config/")));
    }

    #[test]
    fn custom_overwrite_only_applies_to_matching_executable_title() {
        let s = settings_with_overwrites();
        // Pandora：额外追加 T06-Pandora Output（flags=12，位于 Overwrite 之后、LocalSaves 之前）
        let ml = modlist(&[("ModA", true), ("T06-Pandora Output", true)]);
        let pandora = build_launch_plan(&ctx(), &ml, &s, &exe("Pandora", "F:/g/Pandora.exe"));
        // 2 模组 + Overwrite + 自定义输出追加 + LocalSaves + ProfileDocuments + ProfileLocalAppData = 7
        assert_eq!(pandora.dir_mappings.len(), 7);
        let extra = pandora.dir_mappings.iter().find(|m| m.origin == MappingOrigin::CustomOverwrite).unwrap();
        assert_eq!(extra.source, "D:/GameRoot/Mod/mods/T06-Pandora Output");
        assert_eq!(extra.destination, "D:/GameRoot/StockGame/Data");
        assert_eq!(extra.flags, 12);
        assert_eq!(extra.mod_name.as_deref(), Some("T06-Pandora Output"));
        let pos = |o: MappingOrigin| pandora.dir_mappings.iter().position(|m| m.origin == o).unwrap();
        assert!(pos(MappingOrigin::Mod) < pos(MappingOrigin::Overwrite));
        assert!(pos(MappingOrigin::Overwrite) < pos(MappingOrigin::CustomOverwrite));
        assert!(pos(MappingOrigin::CustomOverwrite) < pos(MappingOrigin::ProfileDocuments));
        assert!(pos(MappingOrigin::ProfileDocuments) < pos(MappingOrigin::LocalSaves));
        assert!(pos(MappingOrigin::LocalSaves) < pos(MappingOrigin::ProfileLocalAppData));
        assert!(validate(&pandora).is_empty());

        // SKSE（标题不匹配任何 custom_overwrites 键）：不追加任何自定义输出
        let skse = build_launch_plan(&ctx(), &ml, &s, &exe("SKSE", "F:/g/skse64_loader.exe"));
        assert_eq!(skse.dir_mappings.len(), 6);
        assert!(skse.dir_mappings.iter().all(|m| m.origin != MappingOrigin::CustomOverwrite));
        assert!(validate(&skse).is_empty());
    }

    #[test]
    fn unmatched_executable_gets_no_custom_overwrite_even_with_multiple_keys() {
        let f = crate::profile::ProfileSettingsFile::from_str(
            "[custom_overwrites]\r\nToolA=SharedOutput\r\nToolB=sharedoutput\r\nToolC=Other Output\r\n",
        );
        let plan = build_launch_plan(&ctx(), &modlist(&[]), &f.settings(), &exe("Unrelated", "F:/t.exe"));
        assert!(plan.dir_mappings.iter().all(|m| m.origin != MappingOrigin::CustomOverwrite));
        // 标题精确匹配 ToolB 时只追加它自己的输出
        let plan_b = build_launch_plan(&ctx(), &modlist(&[]), &f.settings(), &exe("ToolB", "F:/t.exe"));
        let custom: Vec<&str> = plan_b
            .dir_mappings
            .iter()
            .filter(|m| m.origin == MappingOrigin::CustomOverwrite)
            .filter_map(|m| m.mod_name.as_deref())
            .collect();
        assert_eq!(custom, vec!["sharedoutput"]);
    }

    #[test]
    fn local_saves_false_still_maps_to_manager_dir() {
        let f = crate::profile::ProfileSettingsFile::from_str("[General]\r\nLocalSaves=false\r\n");
        let plan = build_launch_plan(&ctx(), &modlist(&[("ModA", true)]), &f.settings(), &exe("T", "F:/t.exe"));
        assert_eq!(plan.dir_mappings.len(), 5); // ModA + Overwrite + 三个本地数据映射
        assert!(plan.dir_mappings.iter().any(|m| m.origin == MappingOrigin::LocalSaves));
        assert!(plan.dir_mappings.iter().any(|m| m.origin == MappingOrigin::ProfileDocuments));
        assert!(plan.dir_mappings.iter().any(|m| m.origin == MappingOrigin::ProfileLocalAppData));
    }

    #[test]
    fn local_settings_false_still_maps_to_manager_dir() {
        let f = crate::profile::ProfileSettingsFile::from_str(
            "[General]\r\nLocalSaves=false\r\nLocalSettings=false\r\n",
        );
        let plan = build_launch_plan(&ctx(), &modlist(&[("ModA", true)]), &f.settings(), &exe("T", "F:/t.exe"));
        assert_eq!(plan.dir_mappings.len(), 5);
        assert!(plan.dir_mappings.iter().any(|m| m.origin == MappingOrigin::ProfileDocuments));
        assert!(validate(&plan).is_empty());
    }

    #[test]
    fn custom_overwrite_for_reads_profile_settings() {
        let s = settings_with_overwrites();
        assert_eq!(custom_overwrite_for(&s, "Pandora").as_deref(), Some("T06-Pandora Output"));
        assert_eq!(custom_overwrite_for(&s, "SKSE"), None);
    }

    #[test]
    fn paths_normalize_backslashes_in_context_and_executable() {
        let mut c = ctx();
        c.game_dir = r"D:\\GameRoot\\StockGame\\".to_owned();
        c.mods_dir = r"D:\GameRoot\Mod\mods\".to_owned();
        let plan = build_launch_plan(&ctx_override(c), &modlist(&[("A", true)]), &ProfileSettings::default(), &exe("T", r"D:\GameData\\x.exe"));
        assert_eq!(plan.game_root, "D:/GameRoot/StockGame");
        assert_eq!(plan.executable_binary, "D:/GameData/x.exe");
        assert_eq!(plan.dir_mappings[0].source, "D:/GameRoot/Mod/mods/A");
        assert_eq!(plan.dir_mappings[0].destination, "D:/GameRoot/StockGame/Data");
        assert_eq!(
            plan.dir_mappings[plan.dir_mappings.len() - 3].destination,
            "C:/Users/u/Documents/My Games/Skyrim Special Edition"
        );
        assert_eq!(
            plan.dir_mappings[plan.dir_mappings.len() - 2].destination,
            "C:/Users/u/Documents/My Games/Skyrim Special Edition/Saves"
        );
        assert_eq!(
            plan.dir_mappings.last().unwrap().destination,
            "C:/Users/u/AppData/Local/Skyrim Special Edition"
        );
        assert!(validate(&plan).is_empty());
    }

    fn ctx_override(c: LaunchContext) -> LaunchContext {
        c
    }

    #[test]
    fn skyrim_game_dirs_returns_data_root() {
        assert_eq!(skyrim_game_dirs(r"D:\GameRoot\StockGame"), vec!["D:/GameRoot/StockGame/Data"]);
    }

    #[test]
    fn validate_flags_empty_executable_game_root_and_bad_paths() {
        let mut plan = build_launch_plan(&ctx(), &modlist(&[]), &ProfileSettings::default(), &exe("T", ""));
        plan.game_root = String::new();
        let issues = validate(&plan);
        assert!(issues.contains(&ValidationIssue::EmptyExecutable));
        assert!(issues.contains(&ValidationIssue::EmptyGameRoot));
        assert!(issues.iter().any(|i| i.to_string().contains("缺少可执行程序")));

        let mut plan2 = build_launch_plan(&ctx(), &modlist(&[]), &ProfileSettings::default(), &exe("T", "F:/g/t.exe"));
        plan2.dir_mappings[0].source = "F:/g/../evil".to_owned();
        plan2.file_mappings[0].destination = "C:/x\\y.txt".to_owned();
        let issues2 = validate(&plan2);
        assert!(issues2.iter().any(|i| matches!(i, ValidationIssue::InvalidPath { reason, .. } if *reason == "包含 . 或 .. 路径段")));
        assert!(issues2.iter().any(|i| matches!(i, ValidationIssue::InvalidPath { reason, .. } if *reason == "未归一化为正斜杠")));
    }

    #[test]
    fn validate_flags_duplicates_and_order_violation() {
        let mut plan = build_launch_plan(&ctx(), &modlist(&[("A", true)]), &ProfileSettings::default(), &exe("T", "F:/t.exe"));
        let dup = plan.dir_mappings[0].clone();
        plan.dir_mappings.push(dup);
        let issues = validate(&plan);
        assert!(issues.iter().any(|i| matches!(i, ValidationIssue::DuplicateDirMapping { .. })));

        let mut plan2 = build_launch_plan(&ctx(), &modlist(&[("A", true)]), &ProfileSettings::default(), &exe("T", "F:/t.exe"));
        // 把普通模组移到 Overwrite 之后 → 违例
        let first = plan2.dir_mappings.remove(0);
        plan2.dir_mappings.insert(2, first);
        let issues2 = validate(&plan2);
        assert!(issues2.iter().any(|i| matches!(i, ValidationIssue::OrderViolation { .. })));
    }

    #[test]
    fn check_sources_on_disk_reports_missing_paths() {
        let plan = build_launch_plan(&ctx(), &modlist(&[("MissingMod", true)]), &ProfileSettings::default(), &exe("T", "Z:/definitely/not/here.exe"));
        let warnings = check_sources_on_disk(&plan);
        assert!(warnings.iter().any(|w| w.contains("Z:/definitely/not/here.exe")));
        assert!(warnings.iter().any(|w| w.contains("MissingMod")));
        assert!(warnings.iter().any(|w| w.contains("映射源不存在")));
    }
}