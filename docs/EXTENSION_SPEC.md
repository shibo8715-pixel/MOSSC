# MOSSC 扩展生成规范（主题 / 语言 / 工具插件）

本文件是生成 MOSSC 扩展包时的唯一速查规范：**按本文与 `docs/language-keys-zh.txt` 即可直接产出可用文件，无需每次查询源代码**。完整说明、安装步骤、运行时环境变量与示例仍见 `docs/EXTENSIONS.md`。

## 0. 通用约束

- 扩展只安装到软件安装根目录（`mossc-ui.exe` 同级）：
  - 主题：`<安装根目录>/themes/<id>.toml`
  - 语言：`<安装根目录>/languages/<id>.toml`
  - 工具插件：`<安装根目录>/plugins/<id>/`（内含 `plugin.toml`）
- 文件编码：UTF-8（推荐无 BOM）+ LF；解析器也接受 BOM/CRLF，但发布产物统一使用 UTF-8 无 BOM + LF。
- MOSSC 使用轻量 TOML 子集解析器，不支持：
  - 嵌套表（如 `[colors.sub]`）、表数组（`[[...]]`）、多行字符串（`"""..."""`）、裸字符串；
  - 支持顶层 `key = "字符串"`、`key = 整数`、`key = ["字符串", ...]`；`[section]`；`#` 注释；双引号字符串转义 `\"`、`\\`、`\n`、`\r`、`\t`；
  - 同一表内重复键会报错；字符串中的 `#` 不会被当作注释。
- 扩展 `format` 固定为整数 `1`。
- `id`：长度 1–48（按字节计），只能包含英文字母、数字、`_`、`-`，首字符必须是字母、数字或 `_`，不能有首尾空白。
- `name`：去除首尾空白后非空，字符数不超过 60；不能与内置项重名（见各类保留名）。不建议包含路径分隔符。
- 安装同 `id` 会覆盖旧版本。
- 生成后自检：UTF-8 无 BOM、LF、`format = 1`、无重复键、无未知字段/令牌、所有字符串双引号闭合、id/name 符合限制。

---

## 1. 主题（`theme-*.toml` / `*.mossc-theme.toml`）

### 1.1 字段

| 字段 | 必需 | 规则 |
| --- | --- | --- |
| `format` | 是 | 整数 `1` |
| `id` | 是 | 见通用规则；不能为内置保留值 `blue` / `purple` / `red` / `green` / `light` / `dark`（不区分大小写） |
| `name` | 是 | 显示名，不能与内置主题名重名：`蓝色` `Blue` `紫色` `Purple` `红色` `Red` `绿色` `Green` `浅色` `Light` `深色` `Dark` |
| `base` | 否 | `"light"` 或 `"dark"`，缺省为 `"dark"`；`light` 以内置蓝色白底主题为基底，`dark` 以内置深色主题为基底 |
| `[colors]` | 是 | 至少 1 条；只允许下列令牌名，未知令牌直接报错 |

颜色值必须是带双引号的 `"#RRGGBB"`（6 位十六进制、大小写不限）。未填写的令牌沿用 `base` 的默认颜色。

### 1.2 允许的颜色令牌（区分大小写，共 53 个）

```text
PANE
SURFACE
PANEL
SURFACE_LOW
BORDER
SCRIM
BORDER_SOFT
TEXT
MUTED
HOVER
SELECT_BG
SELECT_BAR
SELECT_STRONG
GREEN_BG
GREEN_BAR
GREEN_HOVER
GREEN_ACTIVE
ORANGE_BG
ORANGE_BAR
OVERWRITE_BG
OVERWRITE_MID
OVERWRITE_GLOW
OVERWRITE_DEEP
OVERWRITE_SHINE
OVERWRITE_BORDER
CYAN_BG
CYAN_BAR
TERTIARY_BG
TERTIARY_BAR
DANGER
DANGER_CONTAINER
DANGER_HOVER
DANGER_ACTIVE
WARN
WARN_CONTAINER
WARN_HOVER
WARN_ACTIVE
THUMB_BG
OUTLINE
ON_PRIMARY
ON_TINT
ON_SELECT
ACCENT_COLOR
ACCENT_HOVER
ACCENT_ACTIVE
ACRYLIC_LEFT
ACRYLIC_RIGHT
ROW_LINE
COL_GUIDE
CANVAS_COLOR
LOCK_SURFACE
LOCK_TEXT
LOCK_ACCENT
```

常用语义分组：

- 表面/文字：`PANE` `SURFACE` `PANEL` `SURFACE_LOW` `BORDER` `BORDER_SOFT` `SCRIM` `HOVER` `TEXT` `MUTED` `OUTLINE` `ON_PRIMARY` `ON_TINT` `ON_SELECT` `ROW_LINE` `COL_GUIDE` `CANVAS_COLOR`
- 选中：`SELECT_BG` `SELECT_BAR` `SELECT_STRONG`
- 主强调：`ACCENT_COLOR` `ACCENT_HOVER` `ACCENT_ACTIVE`
- 材质/滚动条：`ACRYLIC_LEFT` `ACRYLIC_RIGHT` `THUMB_BG`
- 启用（绿）：`GREEN_BG` `GREEN_BAR` `GREEN_HOVER` `GREEN_ACTIVE`
- 警告/橙：`ORANGE_BG` `ORANGE_BAR` `WARN` `WARN_CONTAINER` `WARN_HOVER` `WARN_ACTIVE`
- Overwrite：`OVERWRITE_BG` `OVERWRITE_MID` `OVERWRITE_GLOW` `OVERWRITE_DEEP` `OVERWRITE_SHINE` `OVERWRITE_BORDER`
- 信息/三级色：`CYAN_BG` `CYAN_BAR` `TERTIARY_BG` `TERTIARY_BAR`
- 危险（红）：`DANGER` `DANGER_CONTAINER` `DANGER_HOVER` `DANGER_ACTIVE`
- 运行锁定：`LOCK_SURFACE` `LOCK_TEXT` `LOCK_ACCENT`

### 1.3 生成模板与参考

最小模板：

```toml
format = 1
id = "my-theme"
name = "我的主题"
base = "light"

[colors]
PANE = "#FFFFFF"
ACCENT_COLOR = "#DB2777"
ACCENT_HOVER = "#EC4899"
SELECT_BG = "#FCE7F3"
SELECT_BAR = "#DB2777"
```

可参考已生成的浅色粉色主题（`id = "pink"`，`name = "粉色"`，`base = "light"`，25 个令牌）：

```toml
format = 1
id = "pink"
name = "粉色"
base = "light"

[colors]
PANE = "#FFFFFF"
SURFACE = "#FFF7FA"
PANEL = "#FFFFFF"
SURFACE_LOW = "#FDF2F7"
BORDER = "#E8C8D6"
BORDER_SOFT = "#F3DCE6"
TEXT = "#2D1722"
MUTED = "#8A6A78"
HOVER = "#FFF0F6"
SELECT_BG = "#FCE7F3"
SELECT_BAR = "#DB2777"
SELECT_STRONG = "#FBCFE8"
ACCENT_COLOR = "#DB2777"
ACCENT_HOVER = "#EC4899"
ACCENT_ACTIVE = "#BE185D"
CYAN_BG = "#FCE7F3"
CYAN_BAR = "#DB2777"
ON_TINT = "#831843"
ON_SELECT = "#831843"
ACRYLIC_LEFT = "#FBCFE8"
ACRYLIC_RIGHT = "#FFF0F7"
THUMB_BG = "#F0A8C8"
OUTLINE = "#806070"
COL_GUIDE = "#806070"
LOCK_ACCENT = "#F9A8D4"
```

---

## 2. 语言包（`language-*.toml` / `*.mossc-lang.toml`）

### 2.1 字段

| 字段 | 必需 | 规则 |
| --- | --- | --- |
| `format` | 是 | 整数 `1` |
| `id` | 是 | 见通用规则；不能为内置保留值 `zh-CN` / `en-US`（忽略大小写，`_` 视同 `-`） |
| `name` | 是 | 语言显示名，不能与内置名重名：`简体中文` `Simplified Chinese` `美式英语` `American English` |
| `base` | 否 | 目前仅支持 `"zh-CN"`（缺省即 `zh-CN`） |
| `[strings]` | 是 | 1–10000 条；键为界面中文原文（非空、必须加双引号），值为译文双引号字符串（不超过 4000 字符） |

### 2.2 键清单与翻译规则

- **完整界面中文键清单**：见 `docs/language-keys-zh.txt`（每行一个键，按界面/源码出现顺序，当前 581 条）。生成语言包时直接读取该文件，不需要扫描源码。
- 键必须与清单中的中文原文**逐字符一致**（含空格、标点、全角符号）；键不匹配时只是不生效并回退中文，不会导致解析错误。
- 未收录的键自动回退中文原文；也可以只覆盖部分常用键，但发布用语言包建议尽量覆盖完整清单。
- 键和值都使用双引号；若键或值含 `"` 或 `\`，分别转义为 `\"` 与 `\\`；不要在字符串值中写真实换行。
- 键清单中的 `条`、`项`、`文件大小` 等短词也属于正式键，不要因为短而遗漏；不要翻译模组名、插件名、路径或日志内容。
- 建议 `id` 使用与系统语言代码兼容的写法（如 `ru-RU`、`ja-JP`、`de-DE`），便于“跟随系统”自动选择；`name` 用该语言自身名称（如 `Русский`、`日本語`）。
- 参考格式：完整语言包按 `format = 1`、`id`、`name`、`base = "zh-CN"` 与 `[strings]` 表组织，逐条覆盖 `docs/language-keys-zh.txt` 中的中文键即可（例如 `id = "ru-RU"`、`name = "Русский"` 的完整语言包）。

### 2.3 生成模板

```toml
format = 1
id = "xx-XX"
name = "Language Name"
base = "zh-CN"

[strings]
"设置" = "Translation"
"主题" = "Translation"
"语言" = "Translation"
```

---

## 3. 工具插件（`plugin.toml` + 入口文件）

### 3.1 目录结构

```text
my-plugin/
├─ plugin.toml          # 必需
├─ main.py              # runtime = "python" 时的入口（需与 entry 一致）
├─ tool.exe             # runtime = "native" 时的入口（需与 entry 一致）
└─ （可选资源文件）
```

插件安装支持选择插件根目录、包含单个带 `plugin.toml` 子目录的外层目录，或 `.zip` 压缩包；安装时会拒绝符号链接，并以暂存目录替换旧版本。

### 3.2 清单字段

| 字段 | 必需 | 规则 |
| --- | --- | --- |
| `format` | 是 | 整数 `1` |
| `id` | 是 | 通用 id 规则；用作安装目录名 `plugins/<id>/` 与日志文件名 `logs/plugin-<id>.log` |
| `name` | 是 | 显示名；不能与内置插件名重名（内置名：`Mod 前缀管理器` 等，生成时请使用自己的名称） |
| `version` | 否 | 字符串，缺省 `"0.0.0"` |
| `author` | 否 | 作者字符串 |
| `description` | 否 | 说明字符串 |
| `button` | 否 | 侧栏按钮文字，缺省等于 `name` |
| `runtime` | 是 | `"python"`（别名 `py`/`python3`）或 `"native"`（别名 `exe`/`executable`），忽略大小写 |
| `entry` | 是 | 插件目录内的相对路径；不得是绝对路径、含 `..`、根路径或盘符；`python` 必须以 `.py` 结尾，`native` 必须以 `.exe` 结尾；解析时入口文件必须存在 |
| `args` | 否 | 字符串数组（省略或空字符串表示无参数）；最多 32 个参数，每个最多 1000 字符 |

### 3.3 生成模板

Python 插件：

```toml
format = 1
id = "py-example"
name = "Python 示例插件"
version = "1.0.0"
author = "Your Name"
description = "Python 工具插件"
button = "运行工具"
runtime = "python"
entry = "main.py"
args = []
```

Native 插件：

```toml
format = 1
id = "native-example"
name = "原生示例插件"
version = "1.0.0"
description = "原生工具插件"
runtime = "native"
entry = "tool.exe"
args = []
```

启动方式与注入的环境变量（`MOSSC_PLUGIN_API`、`MOSSC_DATA_ROOT`、`MOSSC_GAME_DIR`、`MOSSC_MODS_DIR`、`MOSSC_OVERWRITE_DIR`、`MOSSC_DOWNLOADS_DIR`、`MOSSC_PROFILE`、`MOSSC_PROFILE_DIR`、`MOSSC_PLUGIN_DIR`、`MOSSC_SELECTED_EXECUTABLE`、`MOSSC_APP_ROOT`、`MOSSC_THEMES_DIR`、`MOSSC_THEME`、`MOSSC_DARK`、`MOSSC_LANGUAGE`）详见 `docs/EXTENSIONS.md` 第 3 节。Python 插件需要本机有 `python`、`py -3` 或 `python3`；原生插件直接执行 `.exe`。

---

## 4. 生成前检查清单

1. `format = 1` 为顶层整数；主题/语言/插件的 `id` 符合规范且不与内置保留值冲突。
2. `name` 非空、≤60 字符、非内置保留名。
3. 主题：`[colors]` 非空、令牌名全部在上表、颜色均为 `"#RRGGBB"`。
4. 语言：`[strings]` 键全部来自 `docs/language-keys-zh.txt`（或确认为真实新文案），键/值均带双引号且无未转义引号/换行。
5. 插件：`runtime`、`entry` 扩展名匹配且入口文件存在；`args` 为字符串数组；插件目录不含符号链接。
6. 全文件 UTF-8 无 BOM + LF；不把扩展写入数据根或游戏目录。
