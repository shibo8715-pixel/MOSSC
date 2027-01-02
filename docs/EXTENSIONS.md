# MOSSC 扩展开发规范（主题 / 语言 / 工具插件）

本文档面向第三方创作者与开源使用者，说明 MOSSC 主题文件、语言文件、工具插件的格式规范、安装方式、运行方式与安全注意事项。规范随 MOSSC 扩展格式版本 `format = 1` 生效。

> 三类扩展都只放在 MOSSC 软件本体安装根目录（即 `mossc-ui.exe` 所在目录，下称 `<安装根目录>`）下，不写入数据根目录或游戏目录，也不需要修改程序本体；管理器数据根不会创建或扫描这三类目录：
>
> | 类型 | 安装位置 | 安装入口 |
> | --- | --- | --- |
> | 主题 | `<安装根目录>/themes/<id>.toml` | 左侧栏「工具插件」→ 安装主题 |
> | 语言 | `<安装根目录>/languages/<id>.toml` | 左侧栏「工具插件」→ 安装语言 |
> | 工具插件 | `<安装根目录>/plugins/<id>/`（内含 `plugin.toml`） | 左侧栏「工具插件」→ 安装插件 |

> 安装主题 / 安装语言 / 安装插件都会打开 **MOSSC 应用内资源管理器风格弹窗**（跟随当前管理器主题，可切换桌面 / 下载 / 文档 / 用户目录 / MOSSC 下载 / 各磁盘，支持进入文件夹、上一级与选中文件），不需要离开管理器窗口。选择已安装的文件夹或文件后自动校验并安装。

> **生成扩展速查**：直接按 [`EXTENSION_SPEC.md`](EXTENSION_SPEC.md) 生成主题、语言包与工具插件（含完整主题令牌表、字段限制、模板与检查清单）；生成语言包的中文键清单见 [`language-keys-zh.txt`](language-keys-zh.txt)（每行一个键，无需扫描源码）。

示例文件位于 [`docs/examples/`](examples/)：

- `examples/theme-ocean-night.toml`：外部深色主题
- `examples/language-ja-custom.toml`：外部语言包
- `examples/plugin-python/`：Python 工具插件模板（`plugin.toml` + `main.py`）
- `examples/plugin-rust/`：Rust（native）工具插件模板（`Cargo.toml` + `plugin.toml` + `src/main.rs`）

---

## 0. 通用约定

### 0.1 文件编码与 TOML 子集

- 所有扩展文件均为 UTF-8 纯文本（允许带 UTF-8 BOM 或 CRLF 换行）。
- 使用轻量 TOML 子集，MOSSC 内置解析器不依赖第三方库，支持：
  - 顶层键值：`key = "字符串"`、`key = 整数`、`key = ["字符串", ...]`；
  - 表头：`[section]`，其后直到下一个表头之间的键值属于该表；
  - 注释：`# ...`（整行或行尾值之后；字符串内的 `#` 不会被当成注释）；
  - 字符串：双引号包裹，支持 `\"`、`\\`、`\n`、`\r`、`\t` 转义。
- 不支持嵌套表、表数组（`[[...]]`）、多行字符串（`"""..."""`）和裸字符串（键值必须带双引号）。
- 键大小写敏感；同一表中重复键会报错。

### 0.2 ID 与显示名规则

- `id`：主题、语言、插件的唯一标识。长度 1–48，只能包含英文字母、数字、`_`、`-`，且首字符必须是字母、数字或 `_`。不能有首尾空白。
- `name`：显示在设置下拉框或侧栏中的名称，不能为空、不超过 60 字符，不能包含路径分隔符（插件另有限制），且不能与内置项重名：
  - 主题保留名：`蓝色`、`Blue`、`紫色`、`Purple`、`红色`、`Red`、`绿色`、`Green`、`浅色`、`Light`、`深色`、`Dark`
  - 语言保留名：`简体中文`、`Simplified Chinese`、`美式英语`、`American English`
- 保留 `id`：主题不能使用 `blue` / `purple` / `red` / `green` / `light` / `dark`；语言不能使用 `zh-CN` / `en-US`（不区分大小写，`_` 视同 `-`）。
- 同一个 `id` 重新安装会覆盖旧版本（主题/语言覆盖同名 `.toml`，插件替换旧插件目录）。

---

## 1. 主题文件（`.mossc-theme.toml`）

主题文件描述“基于内置浅色或深色主题，再覆盖部分颜色令牌”。未填写的令牌沿用 `base` 对应内置主题的颜色，因此只写想改的颜色即可。MOSSC 内置四套白底主题（默认 `blue` 蓝色、`purple` 紫色、`red` 红色、`green` 绿色，白色为底色、主题色作为按钮/选中/边框/亚克力区域强调色）和一套深色主题（`dark`）；外部主题的 `base = "light"` 以内置蓝色白底为基底。

### 1.1 字段

| 字段 | 必需 | 说明 |
| --- | --- | --- |
| `format` | 是 | 固定为整数 `1` |
| `id` | 是 | 主题唯一标识，不能是内置保留值 `blue` / `purple` / `red` / `green` / `light` / `dark` |
| `name` | 是 | 主题显示名（显示在顶栏“主题”下拉与设置 → 主题页中），不能与内置显示名重名 |
| `base` | 否 | 底色基底：`"light"` 或 `"dark"`，缺省为 `"dark"`。决定未覆盖令牌的默认颜色，以及系统标题栏/原生控件按浅色还是深色同步 |
| `[colors]` | 是 | 至少填写一个颜色令牌，见 1.2 |

### 1.2 颜色令牌

颜色值必须是带双引号的 `"#RRGGBB"` 十六进制字符串（例如 `"#0B1220"`），不接受 `#RGB`、`"#RRGGBBAA"` 或颜色名。只能使用下表中的令牌名，未知令牌会报错。

按用途分组（令牌名必须完全一致，区分大小写）：

- **基础表面与文字**：`PANE`（主面板底色）、`SURFACE`、`PANEL`、`SURFACE_LOW`、`BORDER`、`BORDER_SOFT`、`SCRIM`、`HOVER`、`TEXT`（正文文字）、`MUTED`（次要文字）、`OUTLINE`、`ON_PRIMARY`、`ON_TINT`、`ON_SELECT`、`ROW_LINE`、`COL_GUIDE`、`CANVAS_COLOR`
- **选中态**：`SELECT_BG`、`SELECT_BAR`、`SELECT_STRONG`
- **主强调色**：`ACCENT_COLOR`、`ACCENT_HOVER`、`ACCENT_ACTIVE`
- **顶部/侧栏材质**：`ACRYLIC_LEFT`、`ACRYLIC_RIGHT`、`THUMB_BG`（滚动条滑块）
- **启用（绿）**：`GREEN_BG`、`GREEN_BAR`、`GREEN_HOVER`、`GREEN_ACTIVE`
- **警告/橙**：`ORANGE_BG`、`ORANGE_BAR`、`WARN`、`WARN_CONTAINER`、`WARN_HOVER`、`WARN_ACTIVE`
- **Overwrite（覆盖区）**：`OVERWRITE_BG`、`OVERWRITE_MID`、`OVERWRITE_GLOW`、`OVERWRITE_DEEP`、`OVERWRITE_SHINE`、`OVERWRITE_BORDER`
- **信息（青/三级色）**：`CYAN_BG`、`CYAN_BAR`、`TERTIARY_BG`、`TERTIARY_BAR`
- **危险（红）**：`DANGER`、`DANGER_CONTAINER`、`DANGER_HOVER`、`DANGER_ACTIVE`
- **运行锁定遮罩**：`LOCK_SURFACE`、`LOCK_TEXT`、`LOCK_ACCENT`

### 1.3 示例

```toml
format = 1
id = "ocean-night"
name = "深海夜色"
base = "dark"

[colors]
PANE = "#0B1220"
SURFACE = "#111A2B"
BORDER = "#22314D"
TEXT = "#E6EEF8"
MUTED = "#93A4BF"
ACCENT_COLOR = "#4FA3E3"
ACCENT_HOVER = "#66B4EE"
SELECT_BG = "#17304D"
SELECT_BAR = "#4FA3E3"
```

### 1.4 安装与切换

1. 点击左侧栏「工具插件」→「安装主题」。
2. 在应用内资源管理器弹窗中进入主题文件所在文件夹，点击选中 `.mossc-theme.toml`（或任意 `.toml` 主题文件），再点击右下角「安装主题」。
3. 校验通过后自动安装到 `<安装根目录>/themes/<id>.toml`，并在主题下拉框中出现新条目；选中并保存设置即可生效。
4. 主题切换后立即刷新配色（包括标题栏明暗同步）；自定义主题的配色选择会写入 `settings.toml` 的 `theme` 字段，下次启动自动恢复。
5. 卸载：在 `<安装根目录>/themes/` 删除对应的 `<id>.toml` 后重启 MOSSC（若当前正在使用该主题，会自动回退到内置主题）。

---

## 2. 语言文件（`.mossc-lang.toml`）

语言包以“中文原文为键、译文为值”的方式覆盖界面文字。内置支持简体中文（`zh-CN`）与美式英语（`en-US`）；第三方语言包以简体中文为基底，只需要写出要翻译的条目，未收录的条目自动回退显示中文原文。

### 2.1 字段

| 字段 | 必需 | 说明 |
| --- | --- | --- |
| `format` | 是 | 固定为整数 `1` |
| `id` | 是 | 语言唯一标识，不能是内置保留值 `zh-CN` / `en-US`（例如 `ja-custom`、`ko-kr`） |
| `name` | 是 | 语言显示名（显示在设置 → 常规 → 语言下拉框中），不能与内置显示名重名 |
| `base` | 否 | 基底语言，目前仅支持 `"zh-CN"`（缺省即 `zh-CN`）。键必须是 MOSSC 界面使用的中文原文 |
| `[strings]` | 是 | 至少 1 条，最多 10000 条。键为中文原文，值为对应译文；键不能为空，单条译文不超过 4000 字符 |

说明：

- `[strings]` 的键建议始终加双引号（例如 `"设置" = "設定"`），以免中文或空格引发解析歧义。
- 键必须与 MOSSC 界面里实际使用的中文原文完全一致（包括空格与标点），否则该条不会命中，只是不生效而不会报错。
- 未收录的键会回退到中文原文；不需要把全部界面文字一次翻完。
- 语言包只影响界面显示文字，不会修改模组名、插件名、路径或日志文件内容。

### 2.2 示例

```toml
format = 1
id = "ja-custom"
name = "日本語"
base = "zh-CN"

[strings]
"设置" = "設定"
"主题" = "テーマ"
"语言" = "言語"
"启动" = "起動"
"安装模组" = "MODをインストール"
```

### 2.3 安装与切换

1. 点击左侧栏「工具插件」→「安装语言」。
2. 在应用内资源管理器弹窗中进入语言文件所在文件夹，点击选中 `.mossc-lang.toml`（或任意 `.toml` 语言文件），再点击右下角「安装语言」。
3. 校验通过后安装到 `<安装根目录>/languages/<id>.toml`，并出现在语言下拉框中；选中并保存设置即切换界面语言。
4. 语言选择会持久化到 `settings.toml` 的 `language` 字段，下次启动自动恢复。
5. 卸载：删除 `<安装根目录>/languages/<id>.toml` 后重启 MOSSC（正在使用的语言若不存在则回退到内置语言）。

> 想获得完整的中文原文键清单？可在已安装的 MOSSC 中搜索源码里 `tr("…")` / `tr_static("…")` 调用（主要位于 `crates/mossc-ui/src/` 与 `crates/mossc-app/src/`），或先只翻译常用菜单和按钮，再逐步补齐。

---

## 3. 工具插件（`<安装根目录>/plugins/<id>/plugin.toml`）

工具插件是“语言无关的清单 + 外部进程入口”：MOSSC 不解析、不内嵌执行脚本，只负责按清单校验并启动一个独立进程（Python 脚本或编译好的原生可执行文件）。因此可以用任何能产出上述入口的语言开发；官方示例提供 Python 与 Rust 两种模板。

### 3.1 目录结构

```text
my-plugin/
├─ plugin.toml        # 必需：插件清单
├─ main.py            # runtime = "python" 时的入口（名字可自定义，需与 entry 一致）
├─ tool.exe           # runtime = "native" 时的入口（Rust/C++/Go 等编译产物）
└─ （其他资源文件，如 data/、lib/、README）
```

> 官方前缀管理器也以工具插件形式提供：`target\release\prefix-manager-plugin.zip`（由 `scripts\pack_prefix_plugin.ps1` 打包，源清单位于 `crates/mossc-ui/src/bin/prefix_manager/plugin.toml`），压缩包内顶层目录为 `prefix-manager/`，内含 `plugin.toml` 与 `prefix-manager.exe`。

安装时点击左侧栏「工具插件」→「安装插件」，在应用内资源管理器弹窗中进入包含 `plugin.toml` 的插件文件夹，点击右下角「安装此插件」即可。也支持选择“外层文件夹”：若该外层文件夹下只有一个包含 `plugin.toml` 的子目录，会自动识别该子目录为插件根目录。安装过程会拒绝符号链接，并使用暂存目录替换旧版本。

### 3.2 清单字段（`plugin.toml`）

| 字段 | 必需 | 说明 |
| --- | --- | --- |
| `format` | 是 | 固定为整数 `1` |
| `id` | 是 | 插件唯一标识，同时用作安装目录名 `<安装根目录>/plugins/<id>/` 和管理器根目录日志名 `<软件安装根目录>/logs/plugin-<id>.log` |
| `name` | 是 | 插件显示名（用于侧栏按钮与状态提示），不能与内置名重名 |
| `version` | 否 | 版本号字符串，缺省 `"0.0.0"` |
| `author` | 否 | 作者 |
| `description` | 否 | 说明文字 |
| `button` | 否 | 侧栏按钮上显示的文字，缺省等于 `name` |
| `runtime` | 是 | `"python"`（别名 `py`、`python3`）或 `"native"`（别名 `exe`、`executable`），不区分大小写 |
| `entry` | 是 | 入口文件相对路径，必须位于插件目录内，不能是绝对路径、不能含 `..` 或盘符。`python` 时必须以 `.py` 结尾；`native` 时必须以 `.exe` 结尾；文件必须存在 |
| `args` | 否 | 传给入口程序的参数数组，例如 `["--profile", "default"]`，最多 32 个、每个不超过 1000 字符；不写或写空字符串表示无参数 |

### 3.3 启动方式

点击左侧栏「工具插件」区域的插件按钮，MOSSC 以独立进程启动插件（运行态或正在启动游戏/可执行程序时会被拦截）：

- **Python 插件**：工作目录为插件目录，依次尝试：
  1. `python <entry> <args...>`
  2. 若系统找不到 `python`，尝试 `py -3 <entry> <args...>`
  3. 再尝试 `python3 <entry> <args...>`
  因此使用 Python 插件的用户需要本机安装 Python 3 并加入 PATH（或安装 Python Launcher `py`）。
- **原生（native）插件**：直接执行 `<插件目录>/<entry> <args...>`，无需额外运行时。Rust 可用 `cargo build --release` 生成单个 exe 后作为 `entry` 打包。

启动参数始终追加在入口之后；标准输入为空（`null`），标准输出与标准错误追加写入 `<软件安装根目录>/logs/plugin-<id>.log`（管理器根目录日志），日志中带启动分隔行。MOSSC 启动插件后立即返回，不会阻塞主界面，也不会自动结束插件进程。

### 3.4 环境变量（插件可读取）

MOSSC 启动插件时会注入以下环境变量，方便插件读取当前实例信息（路径均为本机绝对路径字符串）：

| 变量 | 含义 |
| --- | --- |
| `MOSSC_PLUGIN_API` | 固定为 `1`，表示当前插件接口版本 |
| `MOSSC_DATA_ROOT` | MOSSC 数据根目录 `<数据根>` |
| `MOSSC_GAME_DIR` | 游戏安装目录（由当前实例配置决定） |
| `MOSSC_MODS_DIR` | 模组根目录 |
| `MOSSC_OVERWRITE_DIR` | Overwrite 目录 |
| `MOSSC_DOWNLOADS_DIR` | 下载目录（`<数据根>/downloads`） |
| `MOSSC_PROFILE` | 当前配置档名称 |
| `MOSSC_PROFILE_DIR` | 当前配置档目录 |
| `MOSSC_PLUGIN_DIR` | 当前插件所在目录 |
| `MOSSC_SELECTED_EXECUTABLE` | 当前选中的可执行程序名称（可能为空字符串） |
| `MOSSC_APP_ROOT` | 软件本体安装根目录（`themes/`、`languages/`、`plugins/` 所在目录） |
| `MOSSC_THEMES_DIR` | 外部主题包目录（`<软件安装根目录>/themes`） |
| `MOSSC_THEME` | 主程序当前主题标识（`blue` / `purple` / `red` / `green` / `dark` 或外部主题包 `id`） |
| `MOSSC_DARK` | 主程序当前是否为深色主题（`1` 或 `0`） |
| `MOSSC_LANGUAGE` | 主程序当前界面语言标识（如 `zh-CN` / `en-US`） |

> 注意：这些环境变量只提供信息，插件对文件或游戏目录的任何写操作都由插件自行负责，MOSSC 不会替插件做写保护。请勿在未确认配置的情况下修改游戏目录。

### 3.5 Python 插件模板

`examples/plugin-python/plugin.toml`：

```toml
format = 1
id = "py-example"
name = "Python 示例插件"
version = "1.0.0"
author = "Your Name"
description = "展示 Python 工具插件的最小示例"
button = "打开数据目录"
runtime = "python"
entry = "main.py"
args = []
```

`examples/plugin-python/main.py` 读取环境变量并打开数据根目录（可按需替换为自己的逻辑）：

```python
import os
import sys
from pathlib import Path

def main() -> int:
    root = os.environ.get("MOSSC_DATA_ROOT", "")
    print("MOSSC plugin API:", os.environ.get("MOSSC_PLUGIN_API", "?"))
    print("数据根目录:", root)
    print("游戏目录:", os.environ.get("MOSSC_GAME_DIR", ""))
    print("当前配置档:", os.environ.get("MOSSC_PROFILE", ""))
    # 示例：不依赖第三方库，只做一次只读检查。
    if root and Path(root).is_dir():
        print("根目录存在，条目数:", len(list(Path(root).iterdir())))
    return 0

if __name__ == "__main__":
    sys.exit(main())
```

### 3.6 Rust（native）插件模板

`examples/plugin-rust/Cargo.toml`（独立 crate，不与 MOSSC 主工作区共享依赖，离线构建可用零依赖标准库）：

```toml
[package]
name = "mossc-plugin-example"
version = "0.1.0"
edition = "2021"

[workspace]

[profile.release]
opt-level = "s"
lto = true
strip = true
```

`examples/plugin-rust/src/main.rs` 只使用标准库读取环境变量并打印信息，随后可替换成自己的功能（调用游戏工具、处理文本、生成补丁等）：

```rust
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    println!("MOSSC plugin API: {}", env::var("MOSSC_PLUGIN_API").unwrap_or_else(|_| "?".into()));
    println!("数据根目录: {}", env::var("MOSSC_DATA_ROOT").unwrap_or_default());
    println!("游戏目录: {}", env::var("MOSSC_GAME_DIR").unwrap_or_default());
    println!("当前配置档: {}", env::var("MOSSC_PROFILE").unwrap_or_default());
    // 在这里实现插件功能：可用 std::fs / std::process 等，也可以自行添加 crates.io 依赖。
    ExitCode::SUCCESS
}
```

构建并打包：

```powershell
cd docs\examples\plugin-rust
cargo build --release
# 将 target\release\mossc-plugin-example.exe 复制到插件目录，例如改名为 tool.exe
```

对应的 `plugin.toml`：

```toml
format = 1
id = "rust-example"
name = "Rust 示例插件"
version = "1.0.0"
author = "Your Name"
description = "展示原生 exe 工具插件的最小示例"
button = "Rust 示例"
runtime = "native"
entry = "tool.exe"
args = []
```

安装：把 `plugin.toml` 与编译好的 `tool.exe` 放进同一个文件夹，在 MOSSC 中点击「安装插件」选择该文件夹即可。

### 3.7 安装、运行与卸载

1. 左侧栏「工具插件」区域点击「安装插件」按钮，在应用内资源管理器弹窗中进入插件文件夹并点击安装。
2. 校验通过后复制到 `<安装根目录>/plugins/<id>/`，侧栏出现名为 `button`（缺省为 `name`）的插件按钮；如从旧版本升级，同 `id` 会整体替换。
3. 点击插件按钮启动插件；状态栏会提示启动结果与 PID，输出在 `<软件安装根目录>/logs/plugin-<id>.log`。
4. 卸载：关闭对应插件进程后删除 `<安装根目录>/plugins/<id>/` 文件夹，重启 MOSSC 即可。

### 3.8 安全与信任提示

- 工具插件是**任意外部程序**：Python 脚本以当前用户权限运行，native exe 同样拥有当前用户权限，可读写文件、启动其他进程和访问网络。**只安装来自可信来源的插件**，安装前请自行检查 `plugin.toml` 与脚本/源码内容。
- MOSSC 在启动插件前只校验清单与入口文件是否存在、路径是否越界，不对插件行为做沙箱隔离。
- 主题与语言文件是纯数据文件，安装时会做格式校验，不执行任何代码；但仍请保持文件来自可信来源。
- 请勿在插件里默认修改游戏安装目录或 USVFS 运行库目录；需要写入时请明确提示用户并在用户确认后操作。

---

## 4. 常见问题

**Q：为什么我的语言包条目没有生效？**
A：检查 `[strings]` 的键是否和界面中的中文原文完全一致（包含标点和空格）；未命中的键会静默回退中文。可先只改一两个明显的词（如“设置”）确认流程，再逐步补齐。

**Q：主题安装报“未知的颜色 Token”或“不是 #RRGGBB 格式”？**
A：令牌必须来自 1.2 的清单，大小写敏感；颜色值必须是带引号的 6 位十六进制，例如 `"#4FA3E3"`。

**Q：Python 插件点击没反应或提示启动失败？**
A：确认本机已安装 Python 3 且 `python` 或 `py` 命令在 PATH 中可用；查看 `<软件安装根目录>/logs/plugin-<id>.log` 与状态栏提示。若入口只写了文件名，确认它在插件目录内且扩展名为 `.py`。

**Q：Rust 插件需要把源码交给 MOSSC 吗？**
A：不需要，`runtime = "native"` 只需要最终编译好的 `.exe`（以及可选的资源文件）和 `plugin.toml`。源码可自行选择是否开源。

**Q：是否支持 Java 或其他语言？**
A：当前 `runtime` 只内置 `python` 与 `native`（任意编译为 Windows `.exe` 的语言均可，如 Rust、C++、Go）。Java 需要额外 JRE 与启动器封装，暂不作为内置运行时；可自行用 native 包装或等待后续版本。

**Q：安装后如何更新扩展？**
A：用新版本重复安装即可：同 `id` 的主题/语言文件覆盖原文件，同 `id` 的插件目录整体替换。当前列表中的设置会即时刷新。