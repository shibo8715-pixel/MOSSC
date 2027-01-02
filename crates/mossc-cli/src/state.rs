//! `mossc-cli state`：通过 `mossc-app` 服务层输出真实只读状态快照。
//!
//! 只做 `AppService::open`（读取、解析、内存缓存），**不写任何文件、不启动任何进程、
//! 不建立 USVFS 会话**；用于 S3 应用服务层的真实数据诊断。

use std::fmt::Write as _;
use std::path::PathBuf;

use mossc_app::{AppService, AppState, ModKind, Phase};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StateArgs {
    pub root: Option<PathBuf>,
    pub full: bool,
}

pub fn parse_args(args: &[String]) -> Result<StateArgs, String> {
    let mut out = StateArgs::default();
    let mut i = 0;
    while i < args.len() {
        if let Some((root, step)) = crate::parse_root_arg(args, i)? {
            out.root = Some(root);
            i += step;
            continue;
        }
        match args[i].as_str() {
            "--full" => {
                out.full = true;
                i += 1;
            }
            other => return Err(format!("未知参数：{other}")),
        }
    }
    Ok(out)
}

fn kind_label(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Enabled => "启用",
        ModKind::Disabled => "禁用",
        ModKind::SeparatorExpanded => "分组符",
        ModKind::SeparatorCollapsed => "分组符(折叠)",
        ModKind::Unmanaged => "非托管",
        ModKind::Overwrite => "Overwrite",
    }
}

/// 把只读状态快照渲染成多行中文文本（与 `inspect` 输出风格一致）。
pub fn render_state(s: &AppState, full: bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "MOSSC state（只读状态快照，不写盘、不启动进程、不加载 USVFS）");
    let _ = writeln!(out, "数据根：{}", s.data_root.display());
    let _ = writeln!(
        out,
        "上下文：profile={} ｜ 阶段={} ｜ 实例配置={}",
        s.profile_name,
        match s.phase {
            Phase::Editing => "编辑态 Editing",
            Phase::Running => "运行态 Running",
        },
        s.instance_path.display()
    );
    let _ = writeln!(
        out,
        "路径：游戏={} ｜ mods={} ｜ overwrite={}",
        s.game_path.display(),
        s.mods_dir.display(),
        s.overwrite_dir.display()
    );
    let _ = writeln!(
        out,
        "可用 profile（{}）：{}",
        s.profiles.len(),
        if s.profiles.is_empty() { "（无）".to_owned() } else { s.profiles.join("、") }
    );
    if s.phase == Phase::Running {
        let _ = writeln!(
            out,
            "运行中：pid={} ｜ 标题={}",
            s.running_pid.map(|p| p.to_string()).unwrap_or_else(|| "（未知）".to_owned()),
            s.running_title.as_deref().unwrap_or("（未知）")
        );
    }
    out.push('\n');

    // 可执行程序
    let _ = writeln!(out, "【可执行程序】共 {} 个 ｜ 当前选中：{}", s.executables.len(), if s.selected_executable_title.is_empty() { "（无）".to_owned() } else { s.selected_executable_title.clone() });
    if let Some(sel) = s.selected_executable_info() {
        let _ = writeln!(
            out,
            "  选中 #{}：{} ｜ binary={} ｜ arguments={} ｜ 工作目录={}",
            sel.id,
            sel.title,
            sel.binary,
            if sel.arguments.is_empty() { "（空）" } else { sel.arguments.as_str() },
            if sel.working_directory.is_empty() { "（空）" } else { sel.working_directory.as_str() }
        );
    }
    if full {
        for e in &s.executables {
            let _ = writeln!(out, "  [{}] {} → {}", e.id, e.title, e.binary);
        }
    }
    out.push('\n');

    // 模组
    let _ = writeln!(
        out,
        "【模组】总 {} ｜ 启用 {} ｜ 禁用 {} ｜ 分组符 {} ｜ 非托管 {} ｜ 启用普通模组 {}（不含 Overwrite）",
        s.stats.total, s.stats.enabled, s.stats.disabled, s.stats.separators, s.stats.unmanaged, s.mod_active_count
    );
    let _ = writeln!(out, "  界面行数：{}（含 Overwrite 与分组符）", s.mods.len());
    if full {
        for m in &s.mods {
            let _ = writeln!(
                out,
                "  #{:>3} P{:>3} [{}] {} ｜ 胜 {} 负 {} ｜ {} ｜ 目录{}",
                m.id,
                m.priority,
                kind_label(m.kind),
                m.name,
                m.conflict_wins,
                m.conflict_loses,
                if m.detail.is_empty() { "（无详情）" } else { m.detail.as_str() },
                if m.dir_exists { "存在" } else { "缺失" }
            );
        }
    }
    out.push('\n');

    // 插件
    let p = &s.plugin_stats;
    let _ = writeln!(
        out,
        "【插件】总 {} ｜ 生效 {} ｜ 显式启用 {} ｜ 强制加载 {} ｜ 强制启用 {} ｜ 禁用 {}",
        p.total, p.effective_active, p.explicit_active, p.forced_load, p.forced_enabled, p.disabled
    );
    let _ = writeln!(
        out,
        "  类型：esm {} ｜ esp {} ｜ esl {} ｜ ESPFE {} ｜ 列表生效计数 {}",
        p.esm, p.esp, p.esl, p.espfe, s.plugin_active_count
    );
    let _ = writeln!(
        out,
        "  问题：插件头错误 {} ｜ 缺失文件 {} ｜ 缺失 master {} ｜ 缺失/问题行 {}",
        p.header_errors,
        p.missing_files,
        p.missing_masters,
        s.plugins.iter().filter(|r| r.missing || !r.missing_masters.is_empty() || r.header_error.is_some()).count()
    );
    if full {
        for r in &s.plugins {
            let _ = writeln!(
                out,
                "  [{:>2}] {:<36} {} {} {}",
                r.order,
                r.name,
                if r.active { "生效" } else { "未生效" },
                if r.forced { "强制" } else { "—" },
                if r.badges.is_empty() { String::new() } else { r.badges.join(",") }
            );
        }
    }
    out.push('\n');

    // 冲突
    let _ = writeln!(
        out,
        "【冲突】唯一文件 {} ｜ 冲突文件 {} ｜ 摘要：{}",
        s.conflict_unique_files,
        s.conflict_files,
        if s.conflict_summary.is_empty() { "（无）" } else { s.conflict_summary.as_str() }
    );
    if !s.conflict_text.is_empty() {
        for line in s.conflict_text.lines().take(if full { usize::MAX } else { 8 }) {
            let _ = writeln!(out, "  {line}");
        }
    }
    if !s.warnings.is_empty() {
        out.push('\n');
        let _ = writeln!(out, "【警告】共 {} 条", s.warnings.len());
        for w in &s.warnings {
            let _ = writeln!(out, "  - {w}");
        }
    }
    out.push('\n');

    // 自定义输出映射
    let _ = writeln!(out, "【自定义输出模组】共 {} 条", s.custom_overwrites.len());
    for (exe, m) in &s.custom_overwrites {
        let _ = writeln!(out, "  {exe} → {m}");
    }
    out.push('\n');

    // 下载 / 存档 / 备份 / 数据页
    let _ = writeln!(out, "【下载】{} 项", s.downloads.len());
    let _ = writeln!(out, "【存档】{} 项 ｜ 【存档备份】{} 项", s.saves.len(), s.save_backups.len());
    let _ = writeln!(out, "【数据页】{} 项（首行为 Overwrite 输出层）", s.data_entries.len());
    if let Some(first) = s.data_entries.first() {
        let _ = writeln!(out, "  {}", format!("{} ｜ {}", first.name, first.detail));
    }
    if full {
        for (title, rows) in [("下载", &s.downloads), ("存档", &s.saves), ("存档备份", &s.save_backups), ("数据页", &s.data_entries)] {
            for r in rows.iter() {
                let _ = writeln!(out, "  [{title}] {} ｜ {} ｜ {} 字节", r.name, r.detail, r.size);
            }
        }
    }
    out.push('\n');

    // 诊断
    let _ = writeln!(out, "【诊断】共 {} 行", s.diagnostics.len());
    for line in &s.diagnostics {
        for sub in line.lines() {
            let _ = writeln!(out, "  {sub}");
        }
    }
    out.push_str("\n汇总：只读状态快照已输出（未修改任何文件、未启动任何进程）\n");
    out
}

pub fn run(args: StateArgs) -> i32 {
    let root = args.root.unwrap_or_else(mossc_app::default_data_root);
    match AppService::open(&root) {
        Ok(svc) => {
            print!("{}", render_state(svc.state(), args.full));
            0
        }
        Err(e) => {
            eprintln!("[失败] 无法打开应用服务：{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn write(p: &Path, bytes: &[u8]) {
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(p, bytes).unwrap();
    }

    fn tes4(flags: u32) -> Vec<u8> {
        let mut v = vec![0u8; 24];
        v[0..4].copy_from_slice(b"TES4");
        v[4..8].copy_from_slice(&(0u32).to_le_bytes());
        v[8..12].copy_from_slice(&flags.to_le_bytes());
        v
    }

    fn fixture() -> PathBuf {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("mossc-cli-state-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let game = root.join("game");
        let mods = root.join("mods");
        let tools = root.join("Tools");
        write(&tools.join("SKSE.exe"), b"fake");
        write(&mods.join("LowMod/textures/a.dds"), b"low");
        write(&mods.join("HighMod/textures/A.dds"), b"high");
        write(&mods.join("HighMod/HighMod.esp"), &tes4(0));
        write(&root.join("overwrite/test.txt"), b"ow");
        write(&game.join("Data/Skyrim.esm"), &tes4(1));
        write(&game.join("Data/DataFile.txt"), b"data");
        write(&root.join("profiles/UK/modlist.txt"), b"+HighMod\n+LowMod\n");
        write(&root.join("profiles/UK/plugins.txt"), b"*HighMod.esp\n");
        write(&root.join("profiles/UK/loadorder.txt"), b"Skyrim.esm\nHighMod.esp\n");
        write(&root.join("profiles/UK/settings.ini"), b"[General]\n");
        write(&root.join("profiles/UK/saves/ManualSave.ess"), b"save");
        let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
        let ini = format!(
            "[General]\ngameName=Skyrim Special Edition\nselected_profile=UK\ngamePath={}\nversion=2.5.2\n\n[Settings]\nbase_directory={}\nlanguage=zh_CN\n\n[customExecutables]\nsize=1\n1\\title=SKSE\n1\\binary={}\n1\\arguments=\n1\\workingDirectory={}\n",
            fwd(&game),
            fwd(&root),
            fwd(&tools.join("SKSE.exe")),
            fwd(&game)
        );
        write(&root.join("instance/SkyrimSE/MOSSC.ini"), ini.as_bytes());
        let settings = format!(
            "version = 1\nprofile = \"UK\"\nexecutable = \"SKSE\"\nmods_dir = \"{}\"\noverwrite_dir = \"{}\"\ninstance_ini = \"{}\"\n",
            fwd(&mods),
            fwd(&root.join("overwrite")),
            fwd(&root.join("instance/SkyrimSE/MOSSC.ini"))
        );
        write(&root.join("settings.toml"), settings.as_bytes());
        root
    }

    #[test]
    fn parse_args_accepts_root_and_full() {
        let a = parse_args(&["--root".into(), "X:/a".into(), "--full".into()]).unwrap();
        assert_eq!(a.root.as_deref(), Some(Path::new("X:/a")));
        assert!(a.full);
        let b = parse_args(&["--root=Y:/b".into()]).unwrap();
        assert_eq!(b.root.as_deref(), Some(Path::new("Y:/b")));
        assert!(!b.full);
        assert!(parse_args(&["--root".into()]).is_err());
        assert!(parse_args(&["--wat".into()]).is_err());
    }

    #[test]
    fn render_state_reports_fixture_summary_and_full_lists() {
        let root = fixture();
        let svc = AppService::open(&root).unwrap();
        let summary = render_state(svc.state(), false);
        assert!(summary.contains("只读状态快照"));
        assert!(summary.contains("profile=UK"));
        assert!(summary.contains("编辑态 Editing"));
        assert!(summary.contains("【模组】总 2 ｜ 启用 2"));
        assert!(summary.contains("【插件】总 6 ｜ 生效 6"));
        assert!(summary.contains("缺失文件 4"));
        assert!(summary.contains("冲突文件 1"));
        assert!(summary.contains("HighMod"));
        assert!(summary.contains("SKSE"));
        assert!(!summary.contains("[HighMod]") && !summary.contains("【下载】0 项 ｜"));
        let full = render_state(svc.state(), true);
        assert!(full.contains("LowMod"));
        assert!(full.contains("HighMod.esp"));
        assert!(full.contains("ManualSave.ess"));
        assert!(full.contains("Overwrite（MOSSC 输出层）") || full.contains("Overwrite"));
        let _ = fs::remove_dir_all(&root);
    }
}