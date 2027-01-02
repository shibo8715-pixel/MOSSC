//! `mossc-cli launch-plan`：对真实数据根做**只读**启动计划干跑。
//!
//! 只读取 settings.toml / profile 文本 / 实例配置，在内存里构建 `LaunchPlan` 并校验；
//! 不写任何文件、不启动任何进程（不会启动 SKSE、游戏或 Pandora）。

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use mossc_core::instance::normalize_windows_path_str;
use mossc_core::launch::{
    build_launch_plan, check_sources_on_disk, validate, LaunchContext, LaunchPlan, MappingOrigin,
};
use mossc_core::modlist::ModList;

use crate::inspect::{load_profile_settings, InspectContext};
use crate::settings;

#[derive(Debug, Default)]
pub struct LaunchPlanArgs {
    pub root: Option<PathBuf>,
    pub executable: Option<String>,
    pub full: bool,
    pub check_disk: bool,
}

pub fn parse_args(args: &[String]) -> Result<LaunchPlanArgs, String> {
    let mut out = LaunchPlanArgs::default();
    let mut i = 0;
    while i < args.len() {
        if let Some((root, step)) = crate::parse_root_arg(args, i)? {
            out.root = Some(root);
            i += step;
            continue;
        }
        match args[i].as_str() {
            "--executable" | "--exe" => {
                let Some(v) = args.get(i + 1) else {
                    return Err("--executable 后面需要给出可执行程序标题".to_owned());
                };
                out.executable = Some(v.clone());
                i += 2;
            }
            other if other.starts_with("--executable=") => {
                out.executable = Some(other["--executable=".len()..].to_owned());
                i += 1;
            }
            "--full" => {
                out.full = true;
                i += 1;
            }
            "--check-disk" => {
                out.check_disk = true;
                i += 1;
            }
            other => return Err(format!("未知参数：{other}")),
        }
    }
    Ok(out)
}

fn fwd(p: &std::path::Path) -> String {
    normalize_windows_path_str(&p.to_string_lossy())
}

fn flags_summary(plan: &LaunchPlan) -> String {
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for m in &plan.dir_mappings {
        *counts.entry(m.flags).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(flags, n)| format!("flags={flags} × {n}"))
        .collect::<Vec<_>>()
        .join("；")
}

fn origin_summary(plan: &LaunchPlan) -> String {
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    for m in &plan.dir_mappings {
        *counts.entry(m.origin.as_str()).or_insert(0) += 1;
    }
    let order = ["mod", "overwrite", "custom-overwrite", "local-saves", "profile-documents", "profile-local-appdata"];
    let mut parts = Vec::new();
    for key in order {
        if let Some(n) = counts.remove(key) {
            parts.push(format!("{key} {n}"));
        }
    }
    for (key, n) in counts {
        parts.push(format!("{key} {n}"));
    }
    parts.join(" / ")
}

fn file_origin_summary(plan: &LaunchPlan) -> String {
    let mut files = 0usize;
    let mut inis = 0usize;
    for m in &plan.file_mappings {
        match m.origin {
            MappingOrigin::ProfileFile => files += 1,
            MappingOrigin::GameIni => inis += 1,
            _ => {}
        }
    }
    format!("profile-file {files} / game-ini {inis}")
}

/// 执行只读干跑，返回进程退出码（0 = 计划有效且无校验问题）。
pub fn run(args: LaunchPlanArgs) -> i32 {
    let root = args
        .root
        .unwrap_or_else(mossc_app::default_data_root);
    println!("MOSSC launch-plan（只读干跑，不写任何文件、不启动任何进程）");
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
        fwd(&ctx.mods_dir),
        fwd(&ctx.game_dir)
    );

    let modlist_raw = match fs::read(ctx.profile_file("modlist.txt")) {
        Ok(r) => r,
        Err(e) => {
            println!("[失败] 读取 modlist.txt 失败：{e}");
            return 1;
        }
    };
    let ml = match ModList::parse(&modlist_raw) {
        Ok(m) => m,
        Err(e) => {
            println!("[失败] 解析 modlist.txt 失败：{e}");
            return 1;
        }
    };
    let (ps_file, _) = match load_profile_settings(&ctx) {
        Ok(v) => v,
        Err(e) => {
            println!("[失败] 读取 profile settings.ini 失败：{e}");
            return 1;
        }
    };
    let ps = ps_file.settings();

    let requested = args
        .executable
        .clone()
        .or_else(|| {
            if s.executable.trim().is_empty() {
                None
            } else {
                Some(s.executable.clone())
            }
        });
    let exe = match requested {
        Some(title) => match ctx.instance.executable_by_title(&title) {
            Some(e) => e,
            None => {
                let mut titles: Vec<String> = ctx
                    .instance
                    .executables
                    .iter()
                    .map(|e| format!("{}：{}", e.title, e.binary))
                    .collect();
                titles.sort();
                println!("[失败] 实例配置中找不到可执行程序“{title}”。可用程序：");
                for t in titles {
                    println!("  - {t}");
                }
                return 1;
            }
        },
        None => match ctx.instance.executables.first() {
            Some(e) => e,
            None => {
                println!("[失败] 实例配置中没有任何可执行程序");
                return 1;
            }
        },
    };

    let lctx = LaunchContext {
        mods_dir: fwd(&ctx.mods_dir),
        overwrite_dir: fwd(&ctx.overwrite_dir),
        profile_dir: fwd(&ctx.profile_dir),
        game_config_dir: fwd(&ctx.game_config_dir),
        game_dir: fwd(&ctx.game_dir),
        local_appdata_dir: fwd(&ctx.local_appdata_dir),
        documents_dir: fwd(&ctx.documents_dir),
    };
    let plan = build_launch_plan(&lctx, &ml, &ps, exe);
    let issues = validate(&plan);

    println!();
    println!("可执行程序：{}", plan.executable_title);
    println!("  程序：{}", plan.executable_binary);
    println!(
        "  参数：{}",
        if plan.arguments.is_empty() { "（无）" } else { plan.arguments.as_str() }
    );
    println!(
        "  工作目录：{}",
        if plan.working_directory.is_empty() { "（未设置）" } else { plan.working_directory.as_str() }
    );
    println!("游戏根：{}", plan.game_root);
    println!(
        "目录映射：{}（{}）；{}",
        plan.dir_mappings.len(),
        origin_summary(&plan),
        flags_summary(&plan)
    );
    println!(
        "文件映射：{}（{}）",
        plan.file_mappings.len(),
        file_origin_summary(&plan)
    );
    for (i, f) in plan.file_mappings.iter().enumerate() {
        println!("  {:>2}. [{}] {} → {}", i + 1, f.origin.as_str(), f.source, f.destination);
    }
    if issues.is_empty() {
        println!("校验问题：0");
    } else {
        println!("校验问题：{}", issues.len());
        for issue in &issues {
            println!("  - {issue}");
        }
    }

    if args.check_disk {
        let warnings = check_sources_on_disk(&plan);
        if warnings.is_empty() {
            println!("磁盘存在性（--check-disk）：全部存在");
        } else {
            println!("磁盘存在性（--check-disk）：{} 条警告", warnings.len());
            for w in warnings.iter().take(20) {
                println!("  - {w}");
            }
            if warnings.len() > 20 {
                println!("  ……另有 {} 条警告未列出", warnings.len() - 20);
            }
        }
    }

    if args.full {
        println!();
        println!("── 完整目录映射（顺序 = USVFS 添加顺序，低 → 高）──");
        for (i, m) in plan.dir_mappings.iter().enumerate() {
            let name = m.mod_name.as_deref().unwrap_or("");
            println!(
                "  {:>3}. [{}{}] flags={} {} → {}",
                i + 1,
                m.origin.as_str(),
                if name.is_empty() { String::new() } else { format!(":{name}") },
                m.flags,
                m.source,
                m.destination
            );
        }
        println!();
        println!("── 完整文件映射 ──");
        for (i, f) in plan.file_mappings.iter().enumerate() {
            println!(
                "  {:>2}. [{}] flags={} {} → {}",
                i + 1,
                f.origin.as_str(),
                f.flags,
                f.source,
                f.destination
            );
        }
    }

    println!();
    let ok = issues.is_empty();
    println!(
        "汇总：目录映射 {} + 文件映射 {}；校验问题 {} 个；{}",
        plan.dir_mappings.len(),
        plan.file_mappings.len(),
        issues.len(),
        if ok { "OK" } else { "FAIL" }
    );
    if ok { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_options() {
        let a = parse_args(&[
            "--root".into(),
            r"F:\X".into(),
            "--executable=SKSE".into(),
            "--full".into(),
        ])
        .unwrap();
        assert_eq!(a.root, Some(PathBuf::from(r"F:\X")));
        assert_eq!(a.executable.as_deref(), Some("SKSE"));
        assert!(a.full);
        assert!(!a.check_disk);
    }

    #[test]
    fn rejects_unknown_and_missing_values() {
        assert!(parse_args(&["--wat".into()]).is_err());
        assert!(parse_args(&["--root".into()]).is_err());
        assert!(parse_args(&["--executable".into()]).is_err());
    }
}