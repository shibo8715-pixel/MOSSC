# 版权与第三方组件说明

## 项目版权

MOSSC（Skyrim Special Edition Mod Manager）  
Copyright (C) 2026 兴趣使然的普通人

本项目按 **GNU General Public License v3.0 or later（GPL-3.0-or-later）** 发布，完整条款见工程根目录 [`LICENSE`](LICENSE)。根目录 `LICENSE` 保留了 USVFS 上游许可证正文与附加许可条款，以满足随软件分发 USVFS 二进制文件的要求。

## USVFS 与 Parallel USVFS

- **usvfs - User-Space Virtual File System, Copyright (C) Sebastian Herbord**
- 上游项目：<https://github.com/ModOrganizer2/usvfs>
- 本工程当前使用的 **Parallel USVFS 1.1.0 Portable**（作者 ThePenguinT，基于 Illustar0 的 Faster USVFS 与 ModOrganizer2/usvfs PR #99 commit `bd4bfc6`）位于 `third_party/parallel-usvfs/prebuilt/v1.1.0-portable/`，原始预构建原件保持不变；其许可证（GPL-3.0-or-later，含 GPLv3 第 7 条 FOSS 链接例外）与第三方库许可位于同目录的 `LICENSE` 与 `licenses/`，对应源码归档位于 `third_party/parallel-usvfs/source/ParallelUSVFS-v1.1.0.zip`，项目地址：<https://github.com/theosw/ParallelUSVFS>。
- 运行期兼容补丁以系统临时目录中的独立副本方式加载；`third_party/faster-usvfs/` 作为历史对照保留，运行时不加载。

## GPUI Kit / GPUI 生态

- `gpui-kit`、`gpui-base`、`gpui-component`、`gpui-kit-assets`（Apache-2.0；内含 Lucide 图标，ISC）
- `gpui` 与 Zed GPUI 相关 crate（Apache-2.0）
- 许可证正文与依赖清单见 `third_party/gpui-kit/`。

## 其他 Rust 依赖

其余依赖 crate 的名称、版本与许可证字段见 `Cargo.lock` 及 `third_party/gpui-kit/THIRD-PARTY-LICENSES.md`；各 crate 的许可证正文随其源码包提供。

## 游戏与商标声明

《The Elder Scrolls V: Skyrim》（《上古卷轴 5：天际》）及相关名称、商标与内容归 Bethesda Softworks / ZeniMax Media 所有。本项目为独立的第三方模组管理工具，与 Bethesda Softworks、ZeniMax Media 及 Mod Organizer 2 官方均无隶属或背书关系；软件不包含游戏本体文件。