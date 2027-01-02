# GPUI Kit / GPUI 生态：许可证与 NOTICE

> 日期：2026-12-25  
> 用途：MOSSC（GPL-3.0-or-later）的 UI 层依赖 GPUI Kit 1.x（Apache-2.0）。本目录保留其许可证正文与说明，满足 Apache-2.0 的保留声明要求。  
> 版本以工程根 `Cargo.lock` 为准。

## 1. 锁定的关键版本（2026-12-25）

| crate | 版本 | 许可证 | 来源 |
|---|---|---|---|
| `gpui-kit` | 1.1.0 | Apache-2.0 | <https://crates.io/crates/gpui-kit> / <https://gpui-kit.com> / <https://github.com/longbridge/gpui-kit> |
| `gpui-base` | 1.1.0 | Apache-2.0 | 同上（GPUI Kit 仓库） |
| `gpui-component` | 1.1.0 | Apache-2.0 | 同上（GPUI Kit 仓库） |
| `gpui-kit-assets` | 1.1.0 | Apache-2.0（内含 Lucide 图标，ISC） | 同上 |
| `gpui`（`gpui-pre` 后端，默认启用） | 0.3.0 | Apache-2.0 | <https://github.com/zed-industries/gpui> |
| `gpui_platform` / `gpui_platform_windows` / `gpui_renderer_wgpu` / `gpui_renderer_d3d11` 等 | 0.3.0 | Apache-2.0 | 同上（Zed GPUI 0.3.0 系列 crate） |
| `gpui-fast` 系列 | 0.1.24 | Apache-2.0 | <https://github.com/longbridge/gpui-fast>（只出现在 `Cargo.lock`，默认后端**未启用**；评估后再决定） |

未启用可选的 `gpui-fast` 后端特性；`Cargo.lock` 中保留其版本记录是因为锁文件与特性无关。

## 2. 本目录文件

| 文件 | 来源 | 说明 |
|---|---|---|
| `LICENSE-APACHE-gpui-kit.txt` | `gpui-base 1.1.0/LICENSE-APACHE` | Apache License 2.0 正文。`gpui-kit 1.1.0` 的 crate 包在 `Cargo.toml` 声明 `license = "Apache-2.0"`，但发布包内未附带 LICENSE 文件；此处使用同仓库 `gpui-base` 的同一 Apache-2.0 正文。 |
| `LICENSE-APACHE-gpui-base-component.txt` | `gpui-base 1.1.0/LICENSE-APACHE`（`gpui-component 1.1.0`、`gpui-component-macros 1.1.0` 文件内容相同） | Apache License 2.0 正文。 |
| `LICENSE-APACHE-gpui-0.3.0.txt` | `gpui 0.3.0/LICENSE-APACHE` | Apache License 2.0 正文（Zed GPUI 生态 crate 同文）。 |
| `LICENSE-gpui-fast-0.1.24.txt` | `gpui-fast 0.1.24/LICENSE` | Apache License 2.0 正文（备用后端，未启用）。 |
| `LICENSE-LUCIDE-icons.txt` | `gpui-kit-assets 1.1.0/LICENSE-LUCIDE` | Lucide 图标许可证（ISC）。 |
| `THIRD-PARTY-LICENSES.md` | 由 `Cargo.lock` 自动汇总 | 全部第三方依赖的版本与 `Cargo.toml` 声明的许可证字段列表，供合规审查索引。 |

## 3. 说明

- GPUI Kit 文档与原创插图另有 CC BY 4.0 许可；本工程未复制其文档内容，仅使用其软件组件。
- 业务层（`mossc-core` / `mossc-app` / `mossc-vfs` / `mossc-cli`）不依赖 GPUI Kit，许可证边界为工程 GPL-3.0-or-later 与第三方各自许可证分开。
- Parallel USVFS 的许可证与来源见 `third_party/parallel-usvfs/`（GPL-3.0-or-later，含 GPLv3 第 7 条 FOSS 链接例外）；历史 Faster USVFS 原件见 `third_party/faster-usvfs/`。