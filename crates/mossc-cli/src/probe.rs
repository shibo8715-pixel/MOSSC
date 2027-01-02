//! `mossc-cli probe`：运行无害隐藏 `cmd.exe` 的 USVFS 集成探测（不启动真实工具/游戏）。

use std::path::PathBuf;

use mossc_vfs::probe::{run_probe, ProbeOptions};

#[derive(Debug, Default)]
pub struct ProbeArgs {
    pub dll: Option<PathBuf>,
    pub timeout_ms: Option<u32>,
    pub keep_temp: bool,
}

pub fn parse_args(args: &[String]) -> Result<ProbeArgs, String> {
    let mut out = ProbeArgs::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dll" => {
                let Some(v) = args.get(i + 1) else {
                    return Err("--dll 后面需要给出 USVFS DLL 路径".to_owned());
                };
                out.dll = Some(PathBuf::from(v));
                i += 2;
            }
            other if other.starts_with("--dll=") => {
                out.dll = Some(PathBuf::from(&other["--dll=".len()..]));
                i += 1;
            }
            "--timeout-ms" => {
                let Some(v) = args.get(i + 1) else {
                    return Err("--timeout-ms 后面需要给出毫秒数".to_owned());
                };
                out.timeout_ms = Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("--timeout-ms 不是有效正整数：{v}"))?,
                );
                i += 2;
            }
            other if other.starts_with("--timeout-ms=") => {
                let v = &other["--timeout-ms=".len()..];
                out.timeout_ms = Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("--timeout-ms 不是有效正整数：{v}"))?,
                );
                i += 1;
            }
            "--keep-temp" => {
                out.keep_temp = true;
                i += 1;
            }
            other => return Err(format!("未知参数：{other}")),
        }
    }
    Ok(out)
}

pub fn run(args: ProbeArgs) -> i32 {
    let mut options = ProbeOptions::default();
    if let Some(dll) = args.dll {
        options.dll_path = Some(dll);
    }
    if let Some(t) = args.timeout_ms {
        if t == 0 {
            eprintln!("参数错误：--timeout-ms 必须大于 0");
            return 2;
        }
        options.timeout_ms = t;
    }
    options.keep_temp = args.keep_temp;
    match run_probe(&options) {
        Ok(report) => {
            println!("{}", report.format_summary());
            report.cli_exit_code()
        }
        Err(e) => {
            eprintln!("探测执行失败：{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_probe_options() {
        let a = parse_args(&[
            "--dll".into(),
            r"D:\x\usvfs_x64.dll".into(),
            "--timeout-ms=5000".into(),
            "--keep-temp".into(),
        ])
        .unwrap();
        assert_eq!(a.dll, Some(PathBuf::from(r"D:\x\usvfs_x64.dll")));
        assert_eq!(a.timeout_ms, Some(5000));
        assert!(a.keep_temp);
    }

    #[test]
    fn rejects_bad_probe_options() {
        assert!(parse_args(&["--dll".into()]).is_err());
        assert!(parse_args(&["--timeout-ms".into(), "abc".into()]).is_err());
        assert!(parse_args(&["--oops".into()]).is_err());
    }
}