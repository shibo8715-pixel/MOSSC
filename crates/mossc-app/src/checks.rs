//! 依赖与前置检查：把插件清单与模组状态汇总为分组问题列表，
//! 供模组列表顶部警告按钮与诊断包使用（只读、纯函数、可单测）。

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::Path;

use crate::model::{CheckCategory, CheckGroup, CheckIssue, HealthReport, ModKind, ModRow, PluginRow};
use mossc_core::meta::ModMeta;

/// 扫描已停用普通模组的顶层插件文件名，用于定位“前置模组未启用”。
///
/// 仅做一层目录读取（不递归），未启用的模组通常只有少量，开销很低。
pub fn collect_disabled_mod_plugins(mods_dir: &Path, mods: &[ModRow]) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for m in mods {
        if m.kind != ModKind::Disabled || !m.dir_exists {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(mods_dir.join(&m.name)) else {
            continue;
        };
        let mut names: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| has_plugin_ext(n))
            .collect();
        if names.is_empty() {
            continue;
        }
        names.sort_by(|a, b| {
            a.to_ascii_lowercase()
                .cmp(&b.to_ascii_lowercase())
                .then_with(|| a.cmp(b))
        });
        out.push((m.name.clone(), names));
    }
    out
}

fn has_plugin_ext(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".esp") || lower.ends_with(".esm") || lower.ends_with(".esl")
}

/// 从顶层扫描得到的文件名中筛出插件名（大小写不敏感排序）。
pub fn plugin_names_from_top_level(files: &[String]) -> Vec<String> {
    let mut names: Vec<String> = files
        .iter()
        .filter(|n| has_plugin_ext(n))
        .cloned()
        .collect();
    names.sort_by(|a, b| {
        a.to_ascii_lowercase()
            .cmp(&b.to_ascii_lowercase())
            .then_with(|| a.cmp(b))
    });
    names
}

/// 检查类别的中文名称（界面按当前语言再翻译，诊断包直接写出）。
pub fn category_label(category: CheckCategory) -> &'static str {
    match category {
        CheckCategory::MissingPrerequisite => "缺失前置模组",
        CheckCategory::MissingMaster => "缺失 Master",
        CheckCategory::MissingPlugin => "缺失插件文件",
        CheckCategory::LoadOrder => "排序异常",
        CheckCategory::HeaderError => "插件文件头异常",
        CheckCategory::DirtyPlugin => "脏插件",
        CheckCategory::GameVersion => "游戏版本不匹配",
    }
}

/// 比较两个版本号字符串；任一方无法解析时返回 None。
/// 统一复用 `mossc_core::version` 的自然数字段比较，模组版本与游戏版本共用同一套语义。
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    mossc_core::version::compare_versions(a, b)
}

/// 根据单个模组元数据判断游戏版本约束；不匹配时返回原因列表。
fn game_version_mismatch_reasons(meta: &ModMeta, current: &str) -> Vec<String> {
    let mut reasons: Vec<String> = Vec::new();
    if let Some(req) = meta.game_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(ord) = compare_versions(current, req) {
            if ord != Ordering::Equal {
                reasons.push(format!("模组标注适配游戏版本 {req}，当前为 {current}"));
            }
        }
    }
    if let Some(min) = meta.min_game_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(Ordering::Less) = compare_versions(current, min) {
            reasons.push(format!("要求游戏版本不低于 {min}，当前为 {current}"));
        }
    }
    if let Some(max) = meta.max_game_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(Ordering::Greater) = compare_versions(current, max) {
            reasons.push(format!("仅支持游戏版本不高于 {max}，当前为 {current}"));
        }
    }
    reasons
}

fn push_game_version_issue(issues: &mut Vec<CheckIssue>, mod_name: &str, meta: &ModMeta, current: &str) {
    let reasons = game_version_mismatch_reasons(meta, current);
    if !reasons.is_empty() {
        issues.push(CheckIssue {
            category: CheckCategory::GameVersion,
            title: format!("游戏版本不匹配：{mod_name}"),
            detail: format!(
                "{}；请确认模组与当前游戏版本匹配，或向模组作者获取对应版本",
                reasons.join("；")
            ),
        });
    }
}

/// 使用已缓存的模组元数据检查游戏版本约束（不访问磁盘）。
pub fn collect_mod_game_version_issues_from_meta(
    mod_metas: &[(&str, Option<&ModMeta>)],
    current_game_version: Option<&str>,
) -> Vec<CheckIssue> {
    let Some(current) = current_game_version.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let mut issues = Vec::new();
    for (name, meta) in mod_metas {
        if let Some(meta) = meta {
            push_game_version_issue(&mut issues, name, meta, current);
        }
    }
    issues
}

/// 汇总“被哪些插件依赖”的简短文案。
fn dependents_text(deps: &[String]) -> String {
    if deps.len() <= 3 {
        deps.join("、")
    } else {
        format!("{} 等 {} 个插件", deps[..3].join("、"), deps.len())
    }
}

/// 根据当前插件行、模组行与已停用模组的顶层插件清单生成检查报告。
///
/// 检查项：
/// - 缺失前置模组：缺失的 Master 来自已停用模组，或对应的前置插件已安装但未启用；
/// - 缺失 Master：启用插件依赖的 Master 在所有目录中都不存在；
/// - 缺失插件文件：插件清单已启用但磁盘上找不到文件；
/// - 排序异常：生效插件排在其 Master 之前，或超出运行时索引上限；
/// - 插件头异常：生效插件 TES4 头解析失败；
/// - 脏插件：生效插件存在 ITM/UDR/NAV 清理提示（按总条数汇总为一条）；
/// - 游戏版本不匹配：模组声明的游戏版本约束或旧版插件格式与当前游戏不符。
pub fn build_health_report(
    plugins: &[PluginRow],
    disabled_mod_plugins: &[(String, Vec<String>)],
) -> HealthReport {
    build_health_report_full(plugins, disabled_mod_plugins, Path::new(""), &[], None)
}

/// 完整健康检查：在 `build_health_report` 的基础上增加“游戏版本不匹配”检查：
/// - 启用插件记录格式版本 / HEDR 版本过旧（旧版天际 LE 插件未转换为特别版）；
/// - 启用模组的 `meta.ini` 声明了游戏版本约束且与当前 `SkyrimSE.exe` 版本不符。
///
/// 该入口直接读盘解析所有启用模组的 `meta.ini`（供测试与独立调用）；
/// 状态刷新请使用 [`build_health_report_with_metas`] 复用内存缓存。
pub fn build_health_report_full(
    plugins: &[PluginRow],
    disabled_mod_plugins: &[(String, Vec<String>)],
    mods_dir: &Path,
    mods: &[ModRow],
    current_game_version: Option<&str>,
) -> HealthReport {
    let mut owned: Vec<(String, Option<ModMeta>)> = Vec::new();
    if current_game_version.is_some() {
        for m in mods.iter().filter(|m| m.kind == ModKind::Enabled) {
            let meta_path = mods_dir.join(&m.name).join("meta.ini");
            let Ok(bytes) = std::fs::read(&meta_path) else {
                continue;
            };
            let Ok(ini) = mossc_core::meta::MetaIni::parse(&bytes) else {
                continue;
            };
            owned.push((m.name.clone(), Some(ini.meta())));
        }
    }
    let refs: Vec<(&str, Option<&ModMeta>)> = owned
        .iter()
        .map(|(name, meta)| (name.as_str(), meta.as_ref()))
        .collect();
    build_health_report_with_metas(
        plugins,
        disabled_mod_plugins,
        &refs,
        current_game_version,
    )
}

/// 使用已缓存的模组元数据生成完整健康检查（不进行磁盘访问）。
pub fn build_health_report_with_metas(
    plugins: &[PluginRow],
    disabled_mod_plugins: &[(String, Vec<String>)],
    mod_metas: &[(&str, Option<&ModMeta>)],
    current_game_version: Option<&str>,
) -> HealthReport {
    let mut prereq: Vec<CheckIssue> = Vec::new();
    let mut missing_master: Vec<CheckIssue> = Vec::new();
    let mut missing_plugin: Vec<CheckIssue> = Vec::new();
    let mut load_order: Vec<CheckIssue> = Vec::new();
    let mut header_error: Vec<CheckIssue> = Vec::new();
    let mut dirty: Vec<CheckIssue> = Vec::new();
    let mut game_version: Vec<CheckIssue> = Vec::new();

    // 生效插件在清单中的位置（与界面显示顺序一致）。
    let mut active_pos: BTreeMap<String, usize> = BTreeMap::new();
    for (i, p) in plugins.iter().enumerate() {
        if p.active && !p.missing {
            active_pos.entry(p.name.to_ascii_lowercase()).or_insert(i);
        }
    }
    // 已安装但未启用的插件（游戏 Data 或已启用模组中可发现）。
    let mut disabled_plugins: BTreeMap<String, &str> = BTreeMap::new();
    for p in plugins.iter().filter(|p| !p.missing && !p.active) {
        disabled_plugins
            .entry(p.name.to_ascii_lowercase())
            .or_insert(p.name.as_str());
    }
    // 已停用模组 → 其顶层提供的插件（小写名 → (模组名, 原插件名)）。
    let mut disabled_mod_owner: BTreeMap<String, (&str, &str)> = BTreeMap::new();
    for (mod_name, names) in disabled_mod_plugins {
        for n in names {
            disabled_mod_owner
                .entry(n.to_ascii_lowercase())
                .or_insert((mod_name.as_str(), n.as_str()));
        }
    }

    // 1) 缺失 Master 汇总：小写名 → (显示名, 依赖它的生效插件列表)。
    let mut missing: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for p in plugins.iter().filter(|p| p.active && !p.missing) {
        for m in &p.missing_masters {
            let entry = missing
                .entry(m.to_ascii_lowercase())
                .or_insert_with(|| (m.clone(), Vec::new()));
            if !entry.1.iter().any(|x| x.eq_ignore_ascii_case(&p.name)) {
                entry.1.push(p.name.clone());
            }
        }
    }
    for (lower, (display, deps)) in &missing {
        let deps_text = dependents_text(deps);
        if let Some(pname) = disabled_plugins.get(lower) {
            prereq.push(CheckIssue {
                category: CheckCategory::MissingPrerequisite,
                title: format!("前置插件未启用：{pname}"),
                detail: format!("已安装但未启用；被 {deps_text} 依赖"),
            });
        } else if let Some((mod_name, plugin_name)) = disabled_mod_owner.get(lower) {
            prereq.push(CheckIssue {
                category: CheckCategory::MissingPrerequisite,
                title: format!("前置模组未启用：{mod_name}"),
                detail: format!("该模组提供 {plugin_name}；被 {deps_text} 依赖"),
            });
        } else {
            missing_master.push(CheckIssue {
                category: CheckCategory::MissingMaster,
                title: format!("缺失 Master：{display}"),
                detail: format!("被 {deps_text} 依赖"),
            });
        }
    }

    // 2) 逐插件检查：缺失文件 / 头错误 / 排序异常 / 脏插件 / 索引溢出。
    let mut dirty_count = 0usize;
    for p in plugins {
        if p.active && p.missing {
            missing_plugin.push(CheckIssue {
                category: CheckCategory::MissingPlugin,
                title: format!("缺失插件文件：{}", p.name),
                detail: "插件清单已启用，但游戏 Data 与已启用模组中均找不到该文件".to_owned(),
            });
            continue;
        }
        if !p.active || p.missing {
            continue;
        }
        if let Some(err) = &p.header_error {
            header_error.push(CheckIssue {
                category: CheckCategory::HeaderError,
                title: format!("插件文件头异常：{}", p.name),
                detail: err.clone(),
            });
        }
        let my_pos = active_pos.get(&p.name.to_ascii_lowercase()).copied();
        if let Some(my_pos) = my_pos {
            for m in &p.masters {
                if let Some(&master_pos) = active_pos.get(&m.to_ascii_lowercase()) {
                    if master_pos > my_pos {
                        load_order.push(CheckIssue {
                            category: CheckCategory::LoadOrder,
                            title: format!("排序异常：{} 排在 {} 之前", p.name, m),
                            detail: format!(
                                "{} 必须在 Master {} 之后加载",
                                p.name, m
                            ),
                        });
                        // 每个插件只报一条排序异常，避免同一插件的多个 Master 刷屏。
                        break;
                    }
                }
            }
        }
        if p.mod_index.is_none() && !p.forced {
            load_order.push(CheckIssue {
                category: CheckCategory::LoadOrder,
                title: format!("超出插件上限：{}", p.name),
                detail: "运行时索引已用尽（常规插件上限 255，Light 插件上限 4096）".to_owned(),
            });
        }
        if p.dirty.is_some() {
            dirty_count += 1;
        }
        // 旧版天际（LE）及更早作品常见 Form Version 20~43；特别版记录格式为 44。
        let old_form = p.form_version.filter(|v| (20..44).contains(v));
        let old_hedr = p.hedr_version.filter(|v| *v > 0 && *v < 1600);
        if old_form.is_some() || old_hedr.is_some() {
            let mut reasons: Vec<String> = Vec::new();
            if let Some(v) = old_form {
                reasons.push(format!("记录格式版本为 {v}（旧版天际为 43，特别版需要 44）"));
            }
            if let Some(v) = old_hedr {
                reasons.push(format!(
                    "插件头格式版本为 {:.2}（特别版通常为 1.70 及以上）",
                    v as f32 / 1000.0
                ));
            }
            game_version.push(CheckIssue {
                category: CheckCategory::GameVersion,
                title: format!("插件版本不匹配：{}", p.name),
                detail: format!(
                    "{}；可能是旧版天际（LE）插件或未转换为特别版，建议用 Creation Kit / xEdit 重新保存为特别版格式",
                    reasons.join("，")
                ),
            });
        }
    }
    if dirty_count > 0 {
        dirty.push(CheckIssue {
            category: CheckCategory::DirtyPlugin,
            title: format!("脏插件：{dirty_count} 个"),
            detail: "存在 ITM/UDR/NAV 记录，建议用 xEdit 清理（详见插件列表标记）".to_owned(),
        });
    }
    game_version.extend(collect_mod_game_version_issues_from_meta(
        mod_metas,
        current_game_version,
    ));

    let buckets: [Vec<CheckIssue>; 7] = [
        prereq,
        missing_master,
        missing_plugin,
        load_order,
        header_error,
        dirty,
        game_version,
    ];
    let mut groups = Vec::new();
    for (category, issues) in CheckCategory::ALL.into_iter().zip(buckets) {
        if !issues.is_empty() {
            groups.push(CheckGroup { category, issues });
        }
    }
    HealthReport { groups }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plugin(name: &str, active: bool) -> PluginRow {
        PluginRow {
            name: name.to_owned(),
            dirty: None,
            detail: String::new(),
            order: 1,
            badge: None,
            badges: Vec::new(),
            active,
            forced: false,
            missing: false,
            mod_index: active.then(|| "00".to_owned()),
            source_mod: None,
            related: false,
            ext: "ESP".into(),
            is_master: false,
            is_light: false,
            is_espfe: false,
            forced_load: false,
            forced_enabled: false,
            explicit_listed: active,
            explicit_active: active,
            missing_masters: Vec::new(),
            header_error: None,
            masters: Vec::new(),
            form_version: None,
            hedr_version: None,
        }
    }

    fn mod_row(name: &str, kind: ModKind) -> ModRow {
        ModRow {
            id: 0,
            name: name.to_owned(),
            detail: String::new(),
            version: None,
            newest_version: None,
            version_status: Default::default(),
            notes: None,
            priority: 1,
            kind,
            badge: None,
            active: kind == ModKind::Enabled,
            collapsed: false,
            conflict_wins: 0,
            conflict_loses: 0,
            related: 0,
            hidden: false,
            dir_exists: true,
        }
    }

    #[test]
    fn clean_plugin_list_has_no_issues() {
        let mut master = plugin("Skyrim.esm", true);
        master.forced = true;
        let mut child = plugin("Mod.esp", true);
        child.masters = vec!["Skyrim.esm".into()];
        let report = build_health_report(&[master, child], &[]);
        assert!(report.is_empty(), "{report:?}");
    }

    #[test]
    fn absent_master_is_reported_as_missing_master() {
        let mut child = plugin("Needs.esp", true);
        child.masters = vec!["Absent.esm".into()];
        child.missing_masters = vec!["Absent.esm".into()];
        let report = build_health_report(&[child], &[]);
        assert_eq!(report.total_issues(), 1);
        let issue = report.issues().next().unwrap();
        assert_eq!(issue.category, CheckCategory::MissingMaster);
        assert!(issue.title.contains("Absent.esm"), "{}", issue.title);
        assert!(issue.detail.contains("Needs.esp"), "{}", issue.detail);
    }

    #[test]
    fn disabled_installed_master_is_reported_as_disabled_prerequisite_plugin() {
        let master = plugin("Dep.esm", false);
        let mut child = plugin("Needs.esp", true);
        child.masters = vec!["Dep.esm".into()];
        child.missing_masters = vec!["Dep.esm".into()];
        let report = build_health_report(&[master, child], &[]);
        let issue = report.issues().next().unwrap();
        assert_eq!(issue.category, CheckCategory::MissingPrerequisite);
        assert!(issue.title.contains("前置插件未启用：Dep.esm"), "{}", issue.title);
        assert!(issue.detail.contains("Needs.esp"), "{}", issue.detail);
    }

    #[test]
    fn master_in_disabled_mod_is_reported_as_disabled_prerequisite_mod() {
        let mut child = plugin("Needs.esp", true);
        child.masters = vec!["FromDisabled.esm".into()];
        child.missing_masters = vec!["FromDisabled.esm".into()];
        let disabled = vec![("OldPack".to_owned(), vec!["FromDisabled.esm".to_owned()])];
        let report = build_health_report(&[child], &disabled);
        let issue = report.issues().next().unwrap();
        assert_eq!(issue.category, CheckCategory::MissingPrerequisite);
        assert!(issue.title.contains("前置模组未启用：OldPack"), "{}", issue.title);
        assert!(issue.detail.contains("FromDisabled.esm"), "{}", issue.detail);
    }

    #[test]
    fn plugin_before_its_master_is_reported_as_load_order_anomaly() {
        let mut child = plugin("Child.esp", true);
        let mut master = plugin("Parent.esm", true);
        master.is_master = true;
        child.masters = vec!["Parent.esm".into()];
        // 顺序：Child 在前，Parent 在后 → 排序异常。
        let report = build_health_report(&[child, master], &[]);
        let issue = report.issues().next().unwrap();
        assert_eq!(issue.category, CheckCategory::LoadOrder);
        assert!(issue.title.contains("Child.esp"), "{}", issue.title);
        assert!(issue.title.contains("Parent.esm"), "{}", issue.title);
    }

    #[test]
    fn active_missing_file_and_header_error_and_dirty_are_grouped() {
        let mut missing = plugin("Gone.esp", true);
        missing.missing = true;
        let mut broken = plugin("Broken.esp", true);
        broken.header_error = Some("TES4 头部被截断".into());
        let mut dirty = plugin("Dirty.esp", true);
        dirty.dirty = Some("ITM".into());
        let report = build_health_report(&[missing, broken, dirty], &[]);
        let cats: Vec<CheckCategory> = report.groups.iter().map(|g| g.category).collect();
        assert_eq!(
            cats,
            vec![
                CheckCategory::MissingPlugin,
                CheckCategory::HeaderError,
                CheckCategory::DirtyPlugin
            ]
        );
        assert!(report
            .issues()
            .any(|i| i.title.contains("缺失插件文件：Gone.esp")));
        assert!(report
            .issues()
            .any(|i| i.title.contains("插件文件头异常：Broken.esp")));
        assert!(report
            .issues()
            .any(|i| i.title.contains("脏插件：1 个")));
    }

    #[test]
    fn active_plugin_without_runtime_index_reports_overflow() {
        let mut p = plugin("Overflow.esp", true);
        p.mod_index = None;
        let report = build_health_report(&[p], &[]);
        let issue = report.issues().next().unwrap();
        assert_eq!(issue.category, CheckCategory::LoadOrder);
        assert!(issue.title.contains("超出插件上限：Overflow.esp"), "{}", issue.title);
    }

    #[test]
    fn collect_disabled_mod_plugins_reads_top_level_plugins_only() {
        let root = std::env::temp_dir().join(format!(
            "mossc-checks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mods = root.join("mods");
        std::fs::create_dir_all(mods.join("Off/textures")).unwrap();
        std::fs::write(mods.join("Off/A.esm"), b"x").unwrap();
        std::fs::write(mods.join("Off/readme.txt"), b"x").unwrap();
        std::fs::write(mods.join("Off/textures/Nested.esp"), b"x").unwrap();
        std::fs::create_dir_all(mods.join("On")).unwrap();
        std::fs::write(mods.join("On/On.esp"), b"x").unwrap();

        let rows = vec![
            mod_row("Off", ModKind::Disabled),
            mod_row("On", ModKind::Enabled),
        ];
        let found = collect_disabled_mod_plugins(&mods, &rows);
        assert_eq!(found, vec![("Off".to_owned(), vec!["A.esm".to_owned()])]);
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn compare_versions_handles_padding_and_invalid_text() {
        assert_eq!(compare_versions("1.6.1170", "1.6.1170.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("1.6.1170.0", "1.6.640.0"), Some(Ordering::Greater));
        assert_eq!(compare_versions("1.5.97", "1.6.1170"), Some(Ordering::Less));
        assert_eq!(compare_versions("1.6.1170", "abc"), None);
    }

    #[test]
    fn game_version_checks_meta_constraints_and_legacy_plugin_format() {
        let root = std::env::temp_dir().join(format!(
            "mossc-version-checks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mods_dir = root.join("mods");
        std::fs::create_dir_all(mods_dir.join("OldTarget")).unwrap();
        std::fs::write(
            mods_dir.join("OldTarget/meta.ini"),
            b"[General]\ngameVersion=1.5.97.0\nmodid=10\n",
        )
        .unwrap();
        std::fs::create_dir_all(mods_dir.join("NeedsNewGame")).unwrap();
        std::fs::write(
            mods_dir.join("NeedsNewGame/meta.ini"),
            b"[General]\nminGameVersion=1.7.0\n",
        )
        .unwrap();
        std::fs::create_dir_all(mods_dir.join("FutureOnly")).unwrap();
        std::fs::write(
            mods_dir.join("FutureOnly/meta.ini"),
            b"[General]\nmaxGameVersion=1.6.640\n",
        )
        .unwrap();
        std::fs::create_dir_all(mods_dir.join("FineMod")).unwrap();
        std::fs::write(
            mods_dir.join("FineMod/meta.ini"),
            b"[General]\ngameVersion=1.6.1170\nminGameVersion=1.6.0\nmaxGameVersion=1.7.0\n",
        )
        .unwrap();
        std::fs::create_dir_all(mods_dir.join("DisabledOld")).unwrap();
        std::fs::write(
            mods_dir.join("DisabledOld/meta.ini"),
            b"[General]\ngameVersion=1.5.97\n",
        )
        .unwrap();
        let rows = vec![
            mod_row("OldTarget", ModKind::Enabled),
            mod_row("NeedsNewGame", ModKind::Enabled),
            mod_row("FutureOnly", ModKind::Enabled),
            mod_row("FineMod", ModKind::Enabled),
            mod_row("DisabledOld", ModKind::Disabled),
        ];

        let mut legacy = plugin("Legacy.esp", true);
        legacy.form_version = Some(43);
        legacy.hedr_version = Some(1400);
        let mut modern = plugin("Modern.esp", true);
        modern.form_version = Some(44);
        modern.hedr_version = Some(1710);
        let report = build_health_report_full(
            &[legacy, modern.clone()],
            &[],
            &mods_dir,
            &rows,
            Some("1.6.1170.0"),
        );
        let issues: Vec<&CheckIssue> = report
            .issues()
            .filter(|i| i.category == CheckCategory::GameVersion)
            .collect();
        assert!(issues.iter().any(|i| i.title.contains("Legacy.esp")), "{issues:?}");
        assert!(!issues.iter().any(|i| i.title.contains("Modern.esp")), "{issues:?}");
        assert!(issues.iter().any(|i| i.title.contains("OldTarget")), "{issues:?}");
        assert!(issues.iter().any(|i| i.title.contains("NeedsNewGame")), "{issues:?}");
        assert!(issues.iter().any(|i| i.title.contains("FutureOnly")), "{issues:?}");
        assert!(!issues.iter().any(|i| i.title.contains("FineMod")), "{issues:?}");
        assert!(!issues.iter().any(|i| i.title.contains("DisabledOld")), "停用模组不提示");
        let legacy_issue = issues.iter().find(|i| i.title.contains("Legacy.esp")).unwrap();
        assert!(legacy_issue.detail.contains("43"), "{}", legacy_issue.detail);
        let old_issue = issues.iter().find(|i| i.title.contains("OldTarget")).unwrap();
        assert!(old_issue.detail.contains("1.6.1170.0"), "{}", old_issue.detail);

        // 当前游戏版本未知时跳过 meta 约束，但旧格式插件仍能识别。
        let report_unknown = build_health_report_full(
            &[modern],
            &[],
            &mods_dir,
            &rows,
            None,
        );
        assert!(report_unknown.is_empty(), "{report_unknown:?}");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}