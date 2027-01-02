//! MOSSC 原生（Rust）工具插件最小示例。
//!
//! 构建：`cargo build --release`，把 `target/release/mossc-plugin-example.exe`
//! 复制到插件目录并重命名为 `tool.exe`，与 `plugin.toml` 放在一起，
//! 然后在 MOSSC 左侧栏「工具插件」→ 安装插件 → 选择该文件夹。

use std::{env, process::ExitCode};

fn env_or_empty(key: &str) -> String {
    env::var(key).unwrap_or_default()
}

fn main() -> ExitCode {
    println!(
        "MOSSC plugin API: {}",
        env::var("MOSSC_PLUGIN_API").unwrap_or_else(|_| "?".into())
    );
    println!("插件目录: {}", env_or_empty("MOSSC_PLUGIN_DIR"));
    println!("数据根目录: {}", env_or_empty("MOSSC_DATA_ROOT"));
    println!("游戏目录: {}", env_or_empty("MOSSC_GAME_DIR"));
    println!("模组目录: {}", env_or_empty("MOSSC_MODS_DIR"));
    println!("当前配置档: {}", env_or_empty("MOSSC_PROFILE"));
    println!("选中的可执行程序: {}", env_or_empty("MOSSC_SELECTED_EXECUTABLE"));

    // 在这里实现插件功能：可使用 std::fs、std::process 等；
    // 也可以按需在 Cargo.toml 中添加 crates.io 依赖，再重新编译为单个 exe。
    ExitCode::SUCCESS
}