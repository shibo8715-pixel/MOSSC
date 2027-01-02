//! `mossc-cli inspect`：对真实数据根做**只读**基准体检（10 项）。
//!
//! 只读取、只解析、只做内存往返比较；**不写任何文件、不启动任何进程、不修改任何配置**。
//! 白名单之外的实例配置字段（如私有节/密钥）一律不读取、不打印。

use std::fs;
use std::path::{Path, PathBuf};

use mossc_app::{default_documents_dir, env_dir, find_instance_ini, list_subdirs};
use mossc_core::conflict::{ConflictCatalog, ConflictLayer};
use mossc_core::instance::{normalize_windows_path_str, InstanceConfig, InstanceFile};
use mossc_core::launch::{build_launch_plan, validate, LaunchContext, MappingOrigin};
use mossc_core::meta::MetaIni;
use mossc_core::modlist::ModList;
use mossc_core::plugin_list::{discover_plugin_files, parse_skyrim_ccc, LoadOrder, PluginList};
use mossc_core::plugins::PluginsTxt;
use mossc_core::profile::ProfileSettingsFile;
use mossc_core::text::TextFile;

use crate::settings::{self, LauncherSettings};

/// S1 真实基准：参与 profile 文本往返的 7 个文件。
pub const PROFILE_TEXT_FILES: [&str; 7] = [
    "modlist.txt",
    "plugins.txt",
    "loadorder.txt",
    "settings.ini",
    "Skyrim.ini",
    "SkyrimPrefs.ini",
    "SkyrimCustom.ini",
];

/// 插件清单基准（只读体检参考值）。
const BASELINE_PLUGINS: (usize, usize, usize, usize, usize, usize, usize, usize, usize, usize) =
    (323, 243, 5, 75, 0, 323, 26, 222, 75, 193);

struct Check {
    ok: bool,
    lines: Vec<String>,
}

impl Check {
    fn new(ok: bool, lines: Vec<String>) -> Self {
        Self { ok, lines }
    }
}

fn fwd(p: &Path) -> String {
    normalize_windows_path_str(&p.to_string_lossy())
}

/// 解析得到的一次只读上下文（`launch-plan` 复用同一套只读解析）。
pub(crate) struct InspectContext {
    pub(crate) root: PathBuf,
    pub(crate) profile_name: String,
    pub(crate) profile_dir: PathBuf,
    pub(crate) instance_ini: PathBuf,
    pub(crate) game_config_dir: PathBuf,
    pub(crate) instance: InstanceConfig,
    pub(crate) mods_dir: PathBuf,
    pub(crate) overwrite_dir: PathBuf,
    pub(crate) game_dir: PathBuf,
    pub(crate) local_appdata_dir: PathBuf,
    pub(crate) documents_dir: PathBuf,
}

impl InspectContext {
    pub(crate) fn resolve(root: &Path, s: &LauncherSettings) -> Result<Self, String> {
        if !root.is_dir() {
            return Err(format!("数据根目录不存在：{}", root.display()));
        }
        let profiles_dir = root.join("profiles");
        let names = list_subdirs(&profiles_dir).map_err(|e| e.0)?;
        let profile_name = if !s.profile.is_empty() {
            s.profile.clone()
        } else if names.len() == 1 {
            names[0].clone()
        } else {
            return Err(format!(
                "settings.toml 的 profile 为空，无法唯一确定 profile（profiles 下发现 {} 个目录：{}）",
                names.len(),
                names.join("、")
            ));
        };
        let profile_dir = profiles_dir.join(&profile_name);
        if !profile_dir.is_dir() {
            return Err(format!("profile 目录不存在：{}", profile_dir.display()));
        }

        let instance_ini = if !s.instance_ini.is_empty() {
            let p = PathBuf::from(&s.instance_ini);
            if p.is_absolute() { p } else { root.join(p) }
        } else {
            find_instance_ini(root, &profile_name).map_err(|e| e.0)?
        };
        let raw = fs::read(&instance_ini)
            .map_err(|e| format!("读取实例配置 {} 失败：{e}", instance_ini.display()))?;
        let file = InstanceFile::parse(&raw)
            .map_err(|e| format!("解析实例配置 {} 失败：{e}", instance_ini.display()))?;
        let instance = file.config();

        let game_dir = instance
            .game_path
            .clone()
            .filter(|p| !p.is_empty())
            .ok_or_else(|| "实例配置缺少 gamePath（无法确定游戏目录）".to_owned())?;
        let mods_dir: PathBuf = if !s.mods_dir.is_empty() {
            PathBuf::from(&s.mods_dir)
        } else {
            // 实例的 base_directory 是模组父目录（如 D:\GameRoot\Mod），模组位于其下的 mods 子目录
            let base = instance
                .base_directory
                .clone()
                .filter(|p| !p.is_empty())
                .ok_or_else(|| "实例配置缺少 base_directory（无法确定模组目录）".to_owned())?;
            PathBuf::from(&base).join("mods")
        };
        let overwrite_dir = if !s.overwrite_dir.is_empty() {
            s.overwrite_dir.clone()
        } else {
            root.join("overwrite").to_string_lossy().into_owned()
        };
        let local_appdata_dir = env_dir("LOCALAPPDATA")
            .or_else(|| env_dir("USERPROFILE").map(|h| h.join("AppData").join("Local")))
            .unwrap_or_default();
        let documents_dir = default_documents_dir().unwrap_or_default();

        Ok(Self {
            root: root.to_path_buf(),
            profile_name,
            profile_dir,
            game_config_dir: instance_ini
                .parent()
                .map(|p| p.join("game-config"))
                .unwrap_or_else(|| root.join("game-config")),
            instance_ini,
            instance,
            mods_dir,
            overwrite_dir: PathBuf::from(&overwrite_dir),
            game_dir: PathBuf::from(&game_dir),
            local_appdata_dir,
            documents_dir,
        })
    }

    pub(crate) fn profile_file(&self, name: &str) -> PathBuf {
        self.profile_dir.join(name)
    }
}

/// 执行只读体检，返回进程退出码（0 = 10 项全 OK）。
pub fn run(root: PathBuf) -> i32 {
    println!("MOSSC inspect（只读诊断，不写任何文件）");
    println!("数据根：{}", root.display());
    let (s, warn) = settings::load(&root);
    if let Some(w) = warn {
        println!("注意：{w}（将使用默认设置）");
    }
    let ctx = match InspectContext::resolve(&root, &s) {
        Ok(c) => c,
        Err(e) => {
            println!("[失败] 无法建立只读上下文：{e}");
            return 1;
        }
    };
    println!(
        "上下文：profile={} ｜ 实例配置={} ｜ mods={} ｜ 游戏={}",
        ctx.profile_name,
        ctx.instance_ini.display(),
        ctx.mods_dir.display(),
        ctx.game_dir.display()
    );
    println!();

    let mut passed = 0usize;
    let titles = [
        "数据根结构",
        "实例配置白名单字段",
        "可执行程序列表",
        "profile 文本文件字节级往返",
        "mods 目录与全部 meta.ini 往返",
        "modlist.txt 解析与统计",
        "profile settings.ini",
        "插件清单合并与插件头统计",
        "冲突扫描（唯一 / 冲突文件）",
        "启动计划干跑映射",
    ];
    let checks = [
        check_root(&ctx),
        check_instance(&ctx),
        check_executables(&ctx),
        check_profile_text_files(&ctx),
        check_meta_roundtrip(&ctx),
        check_modlist(&ctx),
        check_profile_settings(&ctx),
        check_plugins(&ctx),
        check_conflicts(&ctx),
        check_launch_plans(&ctx),
    ];
    for (i, (title, c)) in titles.iter().zip(checks.iter()).enumerate() {
        println!("[{:>2}/10] {} {}", i + 1, if c.ok { "OK  " } else { "FAIL" }, title);
        for line in &c.lines {
            println!("        {line}");
        }
        if c.ok {
            passed += 1;
        }
    }
    println!();
    println!("汇总：{passed}/10 项 OK（只读诊断，未修改任何文件）");
    if passed == 10 { 0 } else { 1 }
}

fn check_root(ctx: &InspectContext) -> Check {
    let dirs = [
        "cache",
        "downloads",
        "install_tmp",
        "instance",
        "overwrite",
        "profiles",
        "save_backups",
        "tool",
    ];
    let mut present = Vec::new();
    let mut missing = Vec::new();
    for d in dirs {
        if ctx.root.join(d).is_dir() {
            present.push(d);
        } else {
            missing.push(d);
        }
    }
    let settings_ok = ctx.root.join("settings.toml").is_file();
    let mut lines = vec![format!(
        "目录 {}/{} 存在；settings.toml {}",
        present.len(),
        dirs.len(),
        if settings_ok { "存在" } else { "缺失" }
    )];
    if !missing.is_empty() {
        lines.push(format!("缺失目录：{}", missing.join("、")));
    }
    let ok = missing.is_empty() && settings_ok;
    Check::new(ok, lines)
}

fn check_instance(ctx: &InspectContext) -> Check {
    let raw = match fs::read(&ctx.instance_ini) {
        Ok(r) => r,
        Err(e) => return Check::new(false, vec![format!("读取失败：{e}")]),
    };
    let file = match InstanceFile::parse(&raw) {
        Ok(f) => f,
        Err(e) => return Check::new(false, vec![format!("解析失败：{e}")]),
    };
    let c = file.config();
    let rt = file.to_bytes() == raw;
    let show = |v: &Option<String>| v.clone().unwrap_or_else(|| "（缺失）".to_owned());
    let lines = vec![
        format!("gameName={}", show(&c.game_name)),
        format!("version={}", show(&c.version)),
        format!("selected_profile={}", show(&c.selected_profile)),
        format!("gamePath={}", show(&c.game_path)),
        format!("base_directory={}", show(&c.base_directory)),
        format!("language={}", show(&c.language)),
        format!(
            "白名单 6 字段读取完成；未修改时字节级往返：{}（其余节/键不读取不打印）",
            if rt { "一致" } else { "不一致" }
        ),
    ];
    let fields_ok = c.game_name.is_some()
        && c.selected_profile.is_some()
        && c.game_path.is_some()
        && c.base_directory.is_some();
    let profile_ok = c.selected_profile.as_deref() == Some(ctx.profile_name.as_str());
    let mut lines = lines;
    if !profile_ok {
        lines.push(format!(
            "注意：selected_profile 与解析使用的 profile“{}”不一致",
            ctx.profile_name
        ));
    }
    Check::new(rt && fields_ok && profile_ok, lines)
}

fn check_executables(ctx: &InspectContext) -> Check {
    let exes = &ctx.instance.executables;
    let mut lines = vec![format!(
        "共 {} 个可执行程序（仅读取 title / binary / arguments / workingDirectory）",
        exes.len()
    )];
    for e in exes {
        lines.push(format!(
            "{:>2}. {}{}  →  {}",
            e.id,
            e.title,
            if e.arguments.is_empty() { String::new() } else { format!("  [参数: {}]", e.arguments) },
            e.binary
        ));
    }
    let ok = !exes.is_empty() && exes.iter().all(|e| !e.title.is_empty() && !e.binary.is_empty());
    Check::new(ok, lines)
}

fn check_profile_text_files(ctx: &InspectContext) -> Check {
    let mut exact = 0usize;
    let mut details = Vec::new();
    let mut ok = true;
    for f in PROFILE_TEXT_FILES {
        let p = ctx.profile_file(f);
        match fs::read(&p) {
            Ok(raw) => match TextFile::parse(&raw) {
                Ok(tf) => {
                    let same = tf.to_bytes() == raw;
                    if same {
                        exact += 1;
                    } else {
                        ok = false;
                    }
                    details.push(format!(
                        "{f}：{} 字节，{} 行，{}",
                        raw.len(),
                        tf.line_count(),
                        if same { "往返一致" } else { "往返不一致" }
                    ));
                }
                Err(e) => {
                    ok = false;
                    details.push(format!("{f}：解析失败（{e}）"));
                }
            },
            Err(e) => {
                ok = false;
                details.push(format!("{f}：读取失败（{e}）"));
            }
        }
    }
    let mut lines = vec![format!("{}/7 个文本文件字节级往返一致", exact)];
    lines.extend(details);
    ok &= exact == PROFILE_TEXT_FILES.len();
    Check::new(ok, lines)
}

fn check_meta_roundtrip(ctx: &InspectContext) -> Check {
    let rd = match fs::read_dir(&ctx.mods_dir) {
        Ok(r) => r,
        Err(e) => return Check::new(false, vec![format!("无法读取模组目录 {}：{e}", ctx.mods_dir.display())]),
    };
    let mut names: Vec<String> = Vec::new();
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        if let Some(n) = entry.file_name().to_str() {
            names.push(n.to_owned());
        }
    }
    names.sort();
    let mut meta_count = 0usize;
    let mut missing = 0usize;
    let mut errors = 0usize;
    let mut mismatches = 0usize;
    let mut problems: Vec<String> = Vec::new();
    for name in &names {
        let p = ctx.mods_dir.join(name).join("meta.ini");
        if !p.is_file() {
            missing += 1;
            problems.push(format!("{name}：缺少 meta.ini"));
            continue;
        }
        meta_count += 1;
        match fs::read(&p) {
            Ok(raw) => match MetaIni::parse(&raw) {
                Ok(m) => {
                    if m.to_bytes() != raw {
                        mismatches += 1;
                        problems.push(format!("{name}：往返不一致"));
                    }
                }
                Err(e) => {
                    errors += 1;
                    problems.push(format!("{name}：解析失败（{e}）"));
                }
            },
            Err(e) => {
                errors += 1;
                problems.push(format!("{name}：读取失败（{e}）"));
            }
        }
    }
    let mut lines = vec![format!(
        "模组目录 {} 个；meta.ini {} 个；解析错误 {}；往返不一致 {}；缺失 meta.ini {}",
        names.len(),
        meta_count,
        errors,
        mismatches,
        missing
    )];
    for p in problems.iter().take(5) {
        lines.push(p.clone());
    }
    if problems.len() > 5 {
        lines.push(format!("……另有 {} 个问题未列出", problems.len() - 5));
    }
    let ok = !names.is_empty() && errors == 0 && mismatches == 0 && missing == 0;
    Check::new(ok, lines)
}

fn check_modlist(ctx: &InspectContext) -> Check {
    let raw = match fs::read(ctx.profile_file("modlist.txt")) {
        Ok(r) => r,
        Err(e) => return Check::new(false, vec![format!("读取失败：{e}")]),
    };
    let ml = match ModList::parse(&raw) {
        Ok(m) => m,
        Err(e) => return Check::new(false, vec![format!("解析失败：{e}")]),
    };
    let s = ml.stats();
    let rt = ml.to_bytes() == raw;
    let sum_ok = s.total == s.enabled + s.disabled + s.separators + s.unmanaged;
    let enabled_low_high = ml.enabled_mods_low_to_high().len();
    let lines = vec![
        format!(
            "条目 {}：启用普通 {} / 禁用普通 {} / 分组符 {} / 非托管 {}（界面含虚拟 +Overwrite 行后共 {} 条）",
            s.total,
            s.enabled,
            s.disabled,
            s.separators,
            s.unmanaged,
            s.total + 1
        ),
        format!(
            "启用模组（低→高）{} 个；分类计数自洽：{}；字节级往返一致：{}",
            enabled_low_high,
            if sum_ok { "是" } else { "否" },
            if rt { "是" } else { "否" }
        ),
    ];
    Check::new(rt && sum_ok && s.total > 0 && enabled_low_high == s.enabled, lines)
}

pub(crate) fn load_profile_settings(ctx: &InspectContext) -> Result<(ProfileSettingsFile, Vec<u8>), String> {
    let raw = fs::read(ctx.profile_file("settings.ini")).map_err(|e| format!("读取失败：{e}"))?;
    let f = ProfileSettingsFile::parse(&raw).map_err(|e| format!("解析失败：{e}"))?;
    Ok((f, raw))
}

fn check_profile_settings(ctx: &InspectContext) -> Check {
    let (f, raw) = match load_profile_settings(ctx) {
        Ok(v) => v,
        Err(e) => return Check::new(false, vec![e]),
    };
    let s = f.settings();
    let rt = f.to_bytes() == raw;
    let mut lines = vec![
        format!(
            "LocalSaves={} ｜ LocalSettings={} ｜ AutomaticArchiveInvalidation={}",
            s.local_saves,
            s.local_settings,
            s.automatic_archive_invalidation
                .map(|b| b.to_string())
                .unwrap_or_else(|| "（缺失）".to_owned())
        ),
        format!("custom_overwrites 共 {} 条：", s.custom_overwrites.len()),
    ];
    for (title, m) in &s.custom_overwrites {
        lines.push(format!("  {title} → {m}"));
    }
    lines.push(format!("未修改时字节级往返：{}", if rt { "一致" } else { "不一致" }));
    Check::new(rt, lines)
}

fn load_modlist(ctx: &InspectContext) -> Result<ModList, String> {
    let raw = fs::read(ctx.profile_file("modlist.txt"))
        .map_err(|e| format!("读取 modlist.txt 失败：{e}"))?;
    ModList::parse(&raw).map_err(|e| format!("解析 modlist.txt 失败：{e}"))
}

fn check_plugins(ctx: &InspectContext) -> Check {
    let ml = match load_modlist(ctx) {
        Ok(m) => m,
        Err(e) => return Check::new(false, vec![e]),
    };
    let plugins_raw = match fs::read(ctx.profile_file("plugins.txt")) {
        Ok(r) => r,
        Err(e) => return Check::new(false, vec![format!("读取 plugins.txt 失败：{e}")]),
    };
    let ptxt = match PluginsTxt::parse(&plugins_raw) {
        Ok(p) => p,
        Err(e) => return Check::new(false, vec![format!("解析 plugins.txt 失败：{e}")]),
    };
    let lo_raw = match fs::read(ctx.profile_file("loadorder.txt")) {
        Ok(r) => r,
        Err(e) => return Check::new(false, vec![format!("读取 loadorder.txt 失败：{e}")]),
    };
    let lo = match LoadOrder::parse(&lo_raw) {
        Ok(l) => l,
        Err(e) => return Check::new(false, vec![format!("解析 loadorder.txt 失败：{e}")]),
    };
    let ccc_raw = fs::read_to_string(ctx.game_dir.join("Skyrim.ccc")).unwrap_or_default();
    let ccc = parse_skyrim_ccc(&ccc_raw);

    // 插件来源：游戏 Data + 启用模组（低→高，后者覆盖前者）
    let mut dirs: Vec<PathBuf> = vec![ctx.game_dir.join("Data")];
    for name in ml.enabled_mods_low_to_high() {
        dirs.push(ctx.mods_dir.join(name));
    }
    let discovered = discover_plugin_files(&dirs);
    let load_order_names: Vec<String> = lo.names().iter().map(|s| (*s).to_owned()).collect();
    let list = PluginList::build(&discovered, &ptxt, &ccc, &load_order_names);
    let s = list.stats;

    let rt = ptxt.to_bytes() == plugins_raw && lo.to_bytes() == lo_raw;
    let index_ok = list.entries.iter().all(|e| {
        if e.effective_active {
            e.runtime_index.is_some()
        } else {
            e.runtime_index.is_none()
        }
    });
    let sum_ok = s.effective_active == s.forced_load + s.forced_enabled + s.explicit_active
        && s.total == list.entries.len()
        && s.total == s.esm + s.esp + s.esl;
    // 合并自洽：清单合并计数自洽、生效插件索引齐全、插件头可解析、无缺失 master、文本文件往返一致。
    // 说明：磁盘缺失文件（例如用户临时停用了含插件的模组）不算自洽失败，但在下方明确列出。
    let self_ok = rt && index_ok && sum_ok && s.header_errors == 0 && s.missing_masters == 0;

    let actual = (
        s.total,
        s.explicit_active,
        s.forced_load,
        s.forced_enabled,
        s.disabled,
        s.effective_active,
        s.esm,
        s.esp,
        s.esl,
        s.espfe,
    );
    let baseline_ok = actual == BASELINE_PLUGINS;
    let missing_names: Vec<String> = list
        .entries
        .iter()
        .filter(|e| e.missing_file && e.effective_active)
        .map(|e| e.name.clone())
        .collect();

    let mut lines = vec![
        format!(
            "插件条目 {}（磁盘发现 {} 个文件）：显式启用 {} / 强制加载 {} / 强制启用 {} / 禁用 {} / 生效 {}",
            s.total, discovered.len(), s.explicit_active, s.forced_load, s.forced_enabled, s.disabled, s.effective_active
        ),
        format!(
            "扩展名：esm {} / esp {} / esl {}；ESPFE {}；插件头解析错误 {}；缺失文件 {}；缺失 master {}",
            s.esm, s.esp, s.esl, s.espfe, s.header_errors, s.missing_files, s.missing_masters
        ),
        format!(
            "合并自洽：{}；生效插件均有运行时索引：{}；plugins.txt / loadorder.txt 字节级往返：{}",
            if sum_ok && s.header_errors == 0 && s.missing_masters == 0 { "是" } else { "否" },
            if index_ok { "是" } else { "否" },
            if rt { "是" } else { "否" }
        ),
        format!(
            "早期基准对照（total, 显式, 强制加载, 强制启用, 禁用, 生效, esm, esp, esl, espfe）：{}",
            if baseline_ok {
                "一致（323 / 243 / 5 / 75 / 0 / 323 / 26 / 222 / 75 / 193）".to_owned()
            } else {
                format!("早期基准 {BASELINE_PLUGINS:?}，当前实际 {actual:?}（随用户启停模组实时变化）")
            }
        ),
        format!(
            "Skyrim.ccc 条目 {}；plugins.txt 行 {}（启用 {}）；loadorder.txt 条目 {}",
            ccc.len(),
            ptxt.len(),
            ptxt.enabled_count(),
            lo.len()
        ),
    ];
    if !missing_names.is_empty() {
        let shown: Vec<String> = missing_names.iter().take(5).cloned().collect();
        lines.push(format!(
            "磁盘上未找到的生效插件 {} 个：{}{}",
            missing_names.len(),
            shown.join("、"),
            if missing_names.len() > 5 { " …" } else { "" }
        ));
    }
    Check::new(self_ok, lines)
}

fn check_conflicts(ctx: &InspectContext) -> Check {
    let ml = match load_modlist(ctx) {
        Ok(m) => m,
        Err(e) => return Check::new(false, vec![e]),
    };
    let enabled = ml.enabled_mods_low_to_high();
    let mut layers: Vec<ConflictLayer> = enabled
        .iter()
        .map(|n| ConflictLayer { name: n.clone(), dir: ctx.mods_dir.join(n) })
        .collect();
    layers.push(ConflictLayer { name: "Overwrite".to_owned(), dir: ctx.overwrite_dir.clone() });
    let catalog = ConflictCatalog::build(&layers);
    let names: Vec<String> = catalog.layer_names().to_vec();
    let report = catalog.report(&names);
    let total = catalog.total_files();
    let sum_ok = report.unique_files + report.conflicting_files == total;
    let mods_with_conflicts = report.mods.iter().filter(|m| m.wins > 0 || m.loses > 0).count();
    let mut lines = vec![
        format!(
            "扫描层 {} 个（启用模组 {} + Overwrite）；不同文件 {} = 唯一 {} + 冲突 {}；参与冲突的层 {} 个",
            layers.len(),
            enabled.len(),
            total,
            report.unique_files,
            report.conflicting_files,
            mods_with_conflicts
        ),
        format!(
            "警告 {} 条；基准参考：唯一约 198573 / 冲突约 9054（随用户操作变化）",
            report.warnings.len()
        ),
    ];
    for w in report.warnings.iter().take(5) {
        lines.push(format!("警告：{w}"));
    }
    let ok = report.warnings.is_empty() && sum_ok && total > 0 && report.conflicting_files > 0;
    Check::new(ok, lines)
}

fn check_launch_plans(ctx: &InspectContext) -> Check {
    let ml = match load_modlist(ctx) {
        Ok(m) => m,
        Err(e) => return Check::new(false, vec![e]),
    };
    let (ps_file, _) = match load_profile_settings(ctx) {
        Ok(v) => v,
        Err(e) => return Check::new(false, vec![e]),
    };
    let ps = ps_file.settings();
    let lctx = LaunchContext {
        mods_dir: fwd(&ctx.mods_dir),
        overwrite_dir: fwd(&ctx.overwrite_dir),
        profile_dir: fwd(&ctx.profile_dir),
        game_config_dir: fwd(&ctx.game_config_dir),
        game_dir: fwd(&ctx.game_dir),
        local_appdata_dir: fwd(&ctx.local_appdata_dir),
        documents_dir: fwd(&ctx.documents_dir),
    };
    let enabled_count = ml.enabled_mods_low_to_high().len();
    let baseline_note = format!(
        "早期基准：启用 393 时 SKSE 396 / Pandora 397（模组 + Overwrite + 本地存档 + Profile 文档 [+ 自定义输出]）；当前启用模组 {} 个，期望随 modlist 实时计算",
        enabled_count
    );
    let mut ok = true;
    let mut lines = Vec::new();
    for title in ["SKSE", "Pandora"] {
        let Some(exe) = ctx.instance.executable_by_title(title) else {
            ok = false;
            lines.push(format!("{title}：实例配置中找不到该可执行程序"));
            continue;
        };
        let has_custom = usize::from(ps.custom_overwrites.contains_key(title));
        // 固定本地映射：本地存档 + Profile 文档 + LOCALAPPDATA 本地目录。
        let expected_dirs = enabled_count + 1 + 3 + has_custom;
        let expected_files = 5usize;
        let plan = build_launch_plan(&lctx, &ml, &ps, exe);
        let issues = validate(&plan);
        let count = |o: MappingOrigin| plan.dir_mappings.iter().filter(|m| m.origin == o).count();
        let dirs = plan.dir_mappings.len();
        let files = plan.file_mappings.len();
        let mut line = format!(
            "{title}：目录映射 {}（期望 {} = 模组 {} + Overwrite {} + 自定义输出 {} + 本地存档 {} + Profile 文档 {} + 本地 AppData {}）；文件映射 {}（期望 {}）；校验问题 {} 个",
            dirs,
            expected_dirs,
            count(MappingOrigin::Mod),
            count(MappingOrigin::Overwrite),
            count(MappingOrigin::CustomOverwrite),
            count(MappingOrigin::LocalSaves),
            count(MappingOrigin::ProfileDocuments),
            count(MappingOrigin::ProfileLocalAppData),
            files,
            expected_files,
            issues.len()
        );
        if !issues.is_empty() {
            let msgs: Vec<String> = issues.iter().map(|i| i.to_string()).collect();
            line.push_str(&format!("；问题：{}", msgs.join("；")));
        }
        lines.push(line);
        let breakdown_ok = count(MappingOrigin::Mod) == enabled_count
            && count(MappingOrigin::Overwrite) == 1
            && count(MappingOrigin::CustomOverwrite) == has_custom
            && count(MappingOrigin::LocalSaves) == 1
            && count(MappingOrigin::ProfileDocuments) == 1
            && count(MappingOrigin::ProfileLocalAppData) == 1;
        if dirs != expected_dirs || files != expected_files || !issues.is_empty() || !breakdown_ok {
            ok = false;
        }
    }
    lines.push(baseline_note);
    lines.push("说明：仅内存干跑映射，不启动 SKSE / 游戏 / 工具，不写任何文件。".to_owned());
    Check::new(ok, lines)
}