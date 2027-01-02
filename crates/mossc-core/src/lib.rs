//! MOSSC 核心数据层（`mossc-core`）。
//!
//! 约束：
//! - 零外部依赖、禁止 `unsafe`；
//! - 不依赖 GPUI Kit、不依赖 `mossc-app` / `mossc-vfs` / `mossc-ui`；
//! - 所有耗时 IO 由上层（`mossc-app` 后台任务队列）调度，本层只提供纯逻辑与显式读写。
//!
//! 模块（S1）：
//! - [`text`]：`TextFile` 无损文本模型（BOM / CRLF·LF·CR / 末行换行 / 字节级往返）
//! - [`ini`]：QSettings 风格 `IniDoc` 无损 INI 文档与值编解码
//! - [`atomic`]：`AtomicStore`（`.autosave` 快照 → 临时文件 → 原子替换）、显式备份与 UTC 时间戳
//! - [`meta`]：`meta.ini` 读取与按字段无损写回
//! - [`modlist`]：`modlist.txt` 解析、启停、分组符、移动/重命名/移除
//! - [`plugins`]：`plugins.txt` 解析与启停（仅切换已有行的 `*`）
//! - [`plugin_header`]：ESP/ESM/ESL 的 TES4 记录头只读解析（不解析 BSA/BA2）
//! - [`plugin_list`]：`Skyrim.ccc` + 本体 5 master 强制加载合并、运行时索引、`loadorder.txt`
//! - [`instance`]：`MOSSC.ini` 白名单读取与可执行程序四键编辑（兼容旧版实例配置迁移）
//! - [`profile`]：profile `settings.ini`（`custom_overwrites` / 本地存档等）与 `Profile` 读入
//! - [`launch`]：`LaunchPlan` 纯数据启动计划
//! - [`conflict`]：冲突扫描、顺序无关冲突目录、`ConflictRelations` 覆盖关系
//! - [`fomod`]：FOMOD 解析/安装向导数据模型（解析与安装落盘在 S6）
//! - [`version`]：统一语义版本比较（自然数字段、子版本前缀与构建元数据）

pub mod archive;
pub mod atomic;
pub mod batch_names;
pub mod bsa;
pub mod conflict;
pub mod fomod;
pub mod ini;
pub mod instance;
pub mod launch;
pub mod meta;
pub mod modlist;
pub mod plugin_header;
pub mod plugin_list;
pub mod plugins;
pub mod profile;
pub mod save;
pub mod text;
pub mod version;

/// 工程版本号（继承自 workspace `Cargo.toml`）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
pub(crate) mod test_support {
    //! 测试用临时目录（不碰真实数据；Drop 时清理）。

    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    pub(crate) struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        pub(crate) fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let name = format!("mossc-core-test-{}-{}-{}", std::process::id(), tag, n);
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("创建测试临时目录");
            Self { path }
        }

        pub(crate) fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_version_is_present() {
        assert_eq!(VERSION, "0.1.0");
        assert_eq!(env!("CARGO_PKG_LICENSE"), "GPL-3.0-or-later");
    }
}