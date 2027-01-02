//! 软件声明原文：主程序“声明”弹窗与安装程序协议页/完成页共用同一份双语文本，避免两处失步。

/// 结构化的第三方项目 / 致谢条目；`label` 为许可证名称或“感谢”。
pub struct StatementItem {
    pub name: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    pub name_en: &'static str,
    pub label_en: &'static str,
    pub detail_en: &'static str,
}

impl StatementItem {
    pub fn name(&self, en: bool) -> &'static str {
        if en { self.name_en } else { self.name }
    }

    pub fn label(&self, en: bool) -> &'static str {
        if en { self.label_en } else { self.label }
    }

    pub fn detail(&self, en: bool) -> &'static str {
        if en { self.detail_en } else { self.detail }
    }
}

/// 本人声明原文（主程序声明弹窗与安装程序协议页共用）。
pub const DEVELOPER_STATEMENT: &str = "本人声明：本软件由作者本人借助 DeepSeek V4.1 Flash 耗费数周时间开发并持续维护，目前缺乏大规模用户测试，可能存在疏漏或不足，希望各位用户多多包涵；使用中如遇问题，欢迎反馈具体情况。";

pub const DEVELOPER_STATEMENT_EN: &str = "Author's statement: I developed and continue to maintain this software myself with the help of DeepSeek V4.1 Flash over several weeks. It has not yet received large-scale user testing and may contain omissions or shortcomings; I ask for your understanding. If you run into problems, feedback with specific details is welcome.";

/// 基本介绍原文。
pub const SOFTWARE_INTRO: &str = "基本介绍：MOSSC 是使用 Rust 与 GPUI Kit 1.1.0 编写的《上古卷轴 5：天际特别版》模组管理器，兼容通用模组管理器的目录结构、配置档案、模组与插件排序、meta.ini 及可选 ESP 约定；支持 modlist.txt / plugins.txt / loadorder.txt 无损读写、模组与插件联动排序、冲突扫描与分组管理、原生 ZIP / 7z 与系统 RAR 封装包安装（含完整性校验与内容根识别）、FOMOD 安装向导、BSA 封装包读取 / 解压 / 打包、Parallel USVFS 1.1.0 虚拟文件系统挂载、N 网 nxm:// 下载与手动更新检查、存档信息与备份、MO2 数据导入、外部主题 / 语言 / 工具插件，以及由用户在软件内手动连接后开启全量数据接管通道的外部 Agent 桥接。软件只管理数据根中的模组、下载与配置，不修改游戏本体文件。";

pub const SOFTWARE_INTRO_EN: &str = "Overview: MOSSC is a mod manager for The Elder Scrolls V: Skyrim Special Edition written in Rust and GPUI Kit 1.1.0. It is compatible with the directory layouts, profiles, mod and plugin ordering, meta.ini, and optional ESP conventions of general-purpose mod managers. It supports lossless modlist.txt / plugins.txt / loadorder.txt handling, synced mod and plugin ordering, conflict scanning and grouping, native ZIP / 7z and system RAR archive installation (with integrity checks and content-root detection), FOMOD install wizards, BSA archive reading / extraction / packing, Parallel USVFS 1.1.0 virtual filesystem mounting, Nexus nxm:// downloads and manual update checks, save information and backups, MO2 data import, external theme / language / tool plugins, and an external Agent bridge that opens a full data-control channel only after the user manually connects an Agent inside the software. The software only manages mods, downloads, and configurations in the data root and does not modify game files.";

/// 开源协议章节导语。
pub const LICENSE_INTRO: &str = "MOSSC 以 GNU General Public License v3.0 or later（GPL-3.0-or-later）发布，完整条款见随程序提供的 LICENSE 文件。下列第三方项目与组件按其各自许可证使用或参考：";

pub const LICENSE_INTRO_EN: &str = "MOSSC is released under the GNU General Public License v3.0 or later (GPL-3.0-or-later); see the LICENSE file distributed with the program for full terms. The following third-party projects and components are used or referenced under their respective licenses:";

/// 第三方项目与组件（名称、许可证、说明）。
pub const THIRD_PARTY_COMPONENTS: &[StatementItem] = &[
    StatementItem {
        name: "GPUI Kit 1.1.0 / GPUI 0.3.0 生态",
        label: "Apache-2.0",
        detail: "界面框架、组件库、主题令牌、虚拟列表与输入控件。",
        name_en: "GPUI Kit 1.1.0 / GPUI 0.3.0 ecosystem",
        label_en: "Apache-2.0",
        detail_en: "UI framework, component library, theme tokens, virtual lists, and input controls.",
    },
    StatementItem {
        name: "Parallel USVFS 1.1.0 Portable",
        label: "GPL-3.0-or-later",
        detail: "当前核心虚拟文件系统（随安装包提供；保持上游预构建原件未修改，运行期兼容补丁独立加载；基于 ModOrganizer2/usvfs PR #99 与 Faster USVFS）。",
        name_en: "Parallel USVFS 1.1.0 Portable",
        label_en: "GPL-3.0-or-later",
        detail_en: "Current core virtual filesystem (bundled with the installer; upstream prebuilt binaries stay unchanged and runtime compatibility patches load separately; based on ModOrganizer2/usvfs PR #99 and Faster USVFS).",
    },
    StatementItem {
        name: "Rust / Cargo 依赖",
        label: "以 Cargo.lock 为准",
        detail: "sevenz-turbo、flate2、crc32fast、embed-resource 等构建或运行期库，另有通过系统 API 调用的 Windows 组件；许可证以各 crate 的 LICENSE 与 Cargo.lock 为准。",
        name_en: "Rust / Cargo dependencies",
        label_en: "As listed in Cargo.lock",
        detail_en: "Build or runtime libraries such as sevenz-turbo, flate2, crc32fast, and embed-resource, plus Windows components called through system APIs; see each crate's LICENSE and Cargo.lock for license details.",
    },
    StatementItem {
        name: "Windows 系统组件",
        label: "Microsoft 许可",
        detail: "Windows 图形与系统 API、curl.exe（N 网 HTTPS 检测与下载）、tar.exe（RAR 解压）及 USVFS 运行库。",
        name_en: "Windows system components",
        label_en: "Microsoft license",
        detail_en: "Windows graphics and system APIs, curl.exe (Nexus HTTPS checks and downloads), tar.exe (RAR extraction), and USVFS runtime libraries.",
    },
];

/// 感谢声明条目。
pub const ACKNOWLEDGEMENTS: &[StatementItem] = &[
    StatementItem {
        name: "GPUI Kit 与 GPUI 项目",
        label: "感谢",
        detail: "感谢作者与贡献者提供 Rust 原生界面框架、组件库和示例，为 MOSSC 的全部窗口与交互打下基础。",
        name_en: "GPUI Kit and GPUI projects",
        label_en: "Thanks",
        detail_en: "Thanks to the authors and contributors for the Rust-native UI framework, component library, and examples that form the foundation of every MOSSC window and interaction.",
    },
    StatementItem {
        name: "Parallel USVFS 1.1.0 Portable（ThePenguinT，基于 Illustar0 的 Faster USVFS 与上游 USVFS PR #99）",
        label: "感谢",
        detail: "感谢提供当前核心虚拟文件系统与 32/64 位并行挂载层，使可执行程序无需写入游戏目录即可看到模组、插件与输出文件；MOSSC 保持其上游原件不变，仅在运行期独立加载兼容补丁。",
        name_en: "Parallel USVFS 1.1.0 Portable (ThePenguinT, based on Illustar0's Faster USVFS and upstream USVFS PR #99)",
        label_en: "Thanks",
        detail_en: "Thanks for providing the current core virtual filesystem and 32/64-bit parallel mount layer, letting executables see mods, plugins, and overwritten files without writing them into the game folder; MOSSC keeps the upstream binaries unchanged and only loads compatibility patches separately at runtime.",
    },
    StatementItem {
        name: "通用模组管理器数据格式",
        label: "感谢",
        detail: "MOSSC 参考公开的目录布局与 profile 配置格式、可选 ESP、冲突提示、实例与配置档案管理、FOMOD 安装流程等通用约定；仅参考设计与文件格式，未打包任何第三方管理器可执行文件或资源。",
        name_en: "General mod manager data formats",
        label_en: "Thanks",
        detail_en: "MOSSC refers to public conventions such as directory layouts, profile formats, optional ESP support, conflict hints, instance and profile management, and FOMOD install flows; only designs and file formats are referenced, and no third-party mod manager executables or resources are bundled.",
    },
    StatementItem {
        name: "libbsarch、dream_archive 与 UESP / xEdit 社区文档",
        label: "感谢",
        detail: "参考 BSA v103/104/105 格式说明、LZ4 帧布局与压缩算法，MOSSC 的 BSA 读取、解压与打包为纯 Rust 独立实现。",
        name_en: "libbsarch, dream_archive, and UESP / xEdit community documentation",
        label_en: "Thanks",
        detail_en: "MOSSC's BSA reading, extraction, and packing are independent pure-Rust implementations based on BSA v103/104/105 specifications and LZ4 frame layout and compression algorithms.",
    },
    StatementItem {
        name: "LOOT 项目与数据",
        label: "感谢",
        detail: "感谢 masterlist/userlist 数据与 ITM/UDR/NAV 脏插件标志，用于插件诊断与冲突提示。",
        name_en: "LOOT project and data",
        label_en: "Thanks",
        detail_en: "Thanks for the masterlist/userlist data and ITM/UDR/NAV dirty-plugin flags used for plugin diagnostics and conflict hints.",
    },
    StatementItem {
        name: "用户与测试反馈",
        label: "感谢",
        detail: "感谢用户提供真实测试数据、功能需求、开发计划与全流程测试反馈，以及所有参与测试和提出建议的朋友。",
        name_en: "User and testing feedback",
        label_en: "Thanks",
        detail_en: "Thanks to users for real testing data, feature requests, development plans, and end-to-end test feedback, and to everyone who tested or offered suggestions.",
    },
];

/// 安全声明条目（中文，英文）。
pub const SECURITY_STATEMENTS: &[(&str, &str)] = &[
    (
        "开源许可说明：MOSSC 免费开源；你可以查看、修改与再分发，再分发修改版本时须保留相同许可并提供对应源代码。本软件按“现状”提供，不附带任何明示或默示担保。",
        "Open source license: MOSSC is free and open source; you may view, modify, and redistribute it. When redistributing modified versions, you must keep the same license and provide the corresponding source code. This software is provided “as is”, without any express or implied warranty.",
    ),
    (
        "不改动游戏本体：MOSSC 不会修改《上古卷轴 5：特别版》的游戏目录与原始文件。模组通过虚拟文件系统（USVFS）在运行期按需挂载，退出游戏后可随时恢复干净环境。",
        "Game files stay untouched: MOSSC does not modify the game folder or original files of The Elder Scrolls V: Skyrim Special Edition. Mods are mounted on demand at runtime through the virtual filesystem (USVFS), and the clean environment is restored after the game exits.",
    ),
    (
        "上游原件不受改动：MOSSC 保留第三方 USVFS 原件不变，运行期修复以独立补丁加载，不破坏上游文件与许可信息。",
        "Upstream binaries stay untouched: MOSSC keeps third-party USVFS binaries unchanged and loads compatibility patches separately at runtime, preserving upstream files and license information.",
    ),
    (
        "凭据仅存本机：N 网用户名与 API Key 只写入当前电脑的数据目录 settings.toml，不会上传到 MOSSC 服务器，不会写入日志，也不会写入游戏或实例配置。",
        "Credentials stay local: the Nexus username and API Key are written only to settings.toml in the data directory on this computer. They are never uploaded to MOSSC servers, never written to logs, and never written to game or instance configuration.",
    ),
    (
        "正版游戏：本软件不包含任何游戏本体、DLC 或盗版内容；使用前请自备合法授权的正版游戏。",
        "Genuine game required: this software does not include any game files, DLC, or pirated content; please use a legally licensed copy of the game.",
    ),
    (
        "人工智能功能：本地 Agent 通道默认关闭；只有你在软件内手动连接外部 Agent 后，才会监听 127.0.0.1 并开放全量数据接管（状态与快照读取、诊断、完整业务命令、批量操作与受控文件操作）。由你自行选择并启动信任的外部 Agent，连接与操作授权完全由你决定。",
        "AI features: the local Agent channel is closed by default. Only after you manually connect an external Agent inside the software does it listen on 127.0.0.1 and open full data control (state/snapshot reads, diagnostics, full business commands, batch operations, and controlled file operations). You choose and start the external Agent you trust; connecting and authorizing actions is entirely up to you.",
    ),
];

pub fn developer_statement(en: bool) -> &'static str {
    if en { DEVELOPER_STATEMENT_EN } else { DEVELOPER_STATEMENT }
}

pub fn software_intro(en: bool) -> &'static str {
    if en { SOFTWARE_INTRO_EN } else { SOFTWARE_INTRO }
}

pub fn license_intro(en: bool) -> &'static str {
    if en { LICENSE_INTRO_EN } else { LICENSE_INTRO }
}

pub fn security_statements(en: bool) -> impl Iterator<Item = &'static str> {
    SECURITY_STATEMENTS
        .iter()
        .map(move |(zh, en_text)| if en { *en_text } else { *zh })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_has_parallel_usvfs_core_and_bilingual_content() {
        assert!(SOFTWARE_INTRO.contains("Parallel USVFS"));
        assert!(SOFTWARE_INTRO_EN.contains("Parallel USVFS"));
        assert!(ACKNOWLEDGEMENTS.iter().any(|item| {
            item.name(false).contains("Parallel USVFS")
                && item.detail(false).contains("核心虚拟文件系统")
                && item.detail(true).contains("core virtual filesystem")
        }));
        assert!(THIRD_PARTY_COMPONENTS
            .iter()
            .all(|item| !item.name(true).is_empty() && !item.detail(true).is_empty()));
        assert_eq!(security_statements(false).count(), SECURITY_STATEMENTS.len());
        assert_eq!(security_statements(true).count(), SECURITY_STATEMENTS.len());
    }
}
