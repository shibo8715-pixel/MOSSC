//! MOSSC 诊断 CLI（`mossc-cli`）。
//!
//! S1：`inspect` 只读基准体检（10 项）。
//! S2：`launch-plan` 只读启动计划干跑；`probe` 无害隐藏 cmd.exe 集成探测。

mod inspect;
mod launch_plan;
mod probe;
mod settings;
mod state;

use std::path::PathBuf;

fn usage() {
    println!("mossc-cli {}（MOSSC 诊断工具，只读为主）", mossc_app::VERSION);
    println!("  core {} / vfs {} / app {}", mossc_app::CORE_VERSION, mossc_app::VFS_VERSION, mossc_app::VERSION);
    println!();
    println!("用法：");
    println!("  mossc-cli inspect [--root <数据根目录>]   只读体检 10 项（默认自动探测数据根）");
    println!("  mossc-cli launch-plan [--root <数据根目录>] [--executable <标题>] [--full] [--check-disk]");
    println!("      只读干跑启动计划（默认用 settings.toml 的 executable；不写文件、不启动进程）");
    println!("      --full 列出全部目录/文件映射；--check-disk 额外检查源路径在磁盘上是否存在");
    println!("  mossc-cli state [--root <数据根目录>] [--full]");
    println!("      只读输出应用服务层状态快照（profile/模组/插件/冲突/可执行程序/诊断；不写盘、不启动进程）");
    println!("      --full 额外列出全部模组/插件行与下载/存档/数据页明细");
    println!("  mossc-cli probe [--dll <usvfs_x64.dll>] [--timeout-ms <毫秒>] [--keep-temp]");
    println!("      隐藏 cmd.exe 的无害 USVFS 集成探测（USVFS 补丁预引导 + 虚拟映射 + 日志/钩子诊断）");
    println!("  环境变量 MOSSC_DATA_ROOT 可覆盖默认数据根。");
    println!("  mossc-cli --version / --help");
}

/// 解析 `--root <目录>` / `--root=<目录>`，返回目录与消耗的参数个数。
fn parse_root_arg(args: &[String], i: usize) -> Result<Option<(PathBuf, usize)>, String> {
    let Some(arg) = args.get(i).map(String::as_str) else {
        return Ok(None);
    };
    if arg == "--root" {
        let Some(v) = args.get(i + 1) else {
            return Err("--root 后面需要给出目录路径".to_owned());
        };
        Ok(Some((PathBuf::from(v), 2)))
    } else if let Some(v) = arg.strip_prefix("--root=") {
        Ok(Some((PathBuf::from(v), 1)))
    } else {
        Ok(None)
    }
}

fn resolve_root(args: &[String]) -> Result<PathBuf, String> {
    let mut root: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        if let Some((path, step)) = parse_root_arg(args, i)? {
            root = Some(path);
            i += step;
            continue;
        }
        return Err(format!("未知参数：{}", args[i]));
    }
    if let Some(r) = root {
        return Ok(r);
    }
    Ok(mossc_app::default_data_root())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("inspect") => match resolve_root(&args[1..]) {
            Ok(root) => {
                let code = inspect::run(root);
                std::process::exit(code);
            }
            Err(e) => {
                eprintln!("参数错误：{e}");
                std::process::exit(2);
            }
        },
        Some("launch-plan") => match launch_plan::parse_args(&args[1..]) {
            Ok(parsed) => {
                let code = launch_plan::run(parsed);
                std::process::exit(code);
            }
            Err(e) => {
                eprintln!("参数错误：{e}");
                std::process::exit(2);
            }
        },
        Some("state") => match state::parse_args(&args[1..]) {
            Ok(parsed) => {
                let code = state::run(parsed);
                std::process::exit(code);
            }
            Err(e) => {
                eprintln!("参数错误：{e}");
                std::process::exit(2);
            }
        },
        Some("probe") => match probe::parse_args(&args[1..]) {
            Ok(parsed) => {
                let code = probe::run(parsed);
                std::process::exit(code);
            }
            Err(e) => {
                eprintln!("参数错误：{e}");
                std::process::exit(2);
            }
        },
        Some("--version") | Some("-V") => {
            println!("mossc-cli {}", mossc_app::VERSION);
            println!("core {} / vfs {} / app {}", mossc_app::CORE_VERSION, mossc_app::VFS_VERSION, mossc_app::VERSION);
        }
        Some("--help") | Some("-h") | Some("help") => usage(),
        None => usage(),
        Some(other) => {
            eprintln!("未知子命令：{other}");
            usage();
            std::process::exit(2);
        }
    }
}