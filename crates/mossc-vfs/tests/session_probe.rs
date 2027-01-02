//! S2 集成探测：真实加载工程自带 USVFS，启动一个隐藏的无害 cmd.exe，验证虚拟映射读取与 USVFS 补丁预引导。

use mossc_vfs::CompatStatus;
use mossc_vfs::probe::{run_probe, ProbeOptions};

#[test]
fn harmless_hidden_cmd_probe_applied() {
    let report = run_probe(&ProbeOptions::default()).expect("探测流程应能执行");
    let summary = report.format_summary();
    println!("{summary}");
    assert!(report.passed, "探测未通过：\n{summary}");
    assert_eq!(report.compat, CompatStatus::Applied, "{summary}");
    assert_eq!(report.exit_code, Some(0), "{summary}");
    assert!(!report.timed_out, "{summary}");
    assert!(report.marker_verified, "{summary}");
    assert!(report.injected_process_count >= 2, "{summary}");
    assert_eq!(report.diagnostics.suspect_count, 0, "{summary}");
    assert!(report.hooks_ok, "{summary}");
    assert!(report.log_file_exists && report.log_file_bytes > 0, "{summary}");
    assert!(report.temp_dir_cleaned, "临时目录应被清理：{summary}");
}