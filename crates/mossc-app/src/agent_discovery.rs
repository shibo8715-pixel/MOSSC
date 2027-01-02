//! 本机外部 Agent 发现：扫描已安装的桌面 Agent 软件与本机 CLI Agent。
//!
//! 仅做只读扫描（不启动任何程序），供“人工智能”弹窗展示可唤醒的外部 Agent。
//! 桌面应用优先扫描数据根下的 `agents/`、`apps/`（便携版），以及 Windows 卸载注册表和常见安装目录。

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::model::{AgentChoice, AgentKind};

/// 选中外部 Agent 后的启动方式。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentLaunch {
    /// 命令行 Agent：以下参数模板启动，`{prompt}` 替换为简短接入提示词。
    Cli { prompt_args: Vec<String> },
    /// 桌面 Agent 软件：仅通用地唤醒程序本身，不绑定任何厂商深链或专用模式参数；
    /// 接入提示词通过剪贴板交由用户在任意窗口/工作模式中粘贴。
    Application,
}

#[derive(Debug, Clone)]
pub struct DiscoveredAgent {
    pub choice: AgentChoice,
    pub launch: AgentLaunch,
}

struct KnownApp {
    key: &'static str,
    name: &'static str,
    /// 路径/注册表文本中用于识别该应用的关键词（小写 ASCII 为主）。
    keywords: &'static [&'static str],
    /// 可执行文件名（大小写不敏感）。
    exe_names: &'static [&'static str],
    /// 常见安装目录名。
    folder_names: &'static [&'static str],
}

fn known_apps() -> Vec<KnownApp> {
    vec![
        KnownApp {
            key: "doubao",
            name: "豆包",
            keywords: &["doubao", "chuntian zhiyun"],
            exe_names: &["Doubao.exe"],
            folder_names: &["Doubao"],
                    },
        KnownApp {
            key: "chatgpt",
            name: "ChatGPT",
            keywords: &["chatgpt", "openai"],
            exe_names: &["ChatGPT.exe"],
            folder_names: &["ChatGPT"],
                    },
        KnownApp {
            key: "claude",
            name: "Claude",
            keywords: &["anthropic", "claude"],
            exe_names: &["Claude.exe"],
            folder_names: &["Claude"],
                    },
        KnownApp {
            key: "cursor",
            name: "Cursor",
            keywords: &["cursor"],
            exe_names: &["Cursor.exe"],
            folder_names: &["Cursor"],
                    },
        KnownApp {
            key: "windsurf",
            name: "Windsurf",
            keywords: &["windsurf"],
            exe_names: &["Windsurf.exe"],
            folder_names: &["Windsurf"],
                    },
        KnownApp {
            key: "trae",
            name: "Trae",
            keywords: &["trae"],
            exe_names: &["Trae.exe", "Trae CN.exe"],
            folder_names: &["Trae", "Trae CN"],
                    },
        KnownApp {
            key: "cherry-studio",
            name: "Cherry Studio",
            keywords: &["cherry studio", "cherrystudio"],
            exe_names: &["Cherry Studio.exe"],
            folder_names: &["Cherry Studio"],
                    },
        KnownApp {
            key: "chatbox",
            name: "Chatbox",
            keywords: &["chatbox"],
            exe_names: &["Chatbox.exe"],
            folder_names: &["Chatbox"],
                    },
        KnownApp {
            key: "anythingllm",
            name: "AnythingLLM",
            keywords: &["anythingllm"],
            exe_names: &["AnythingLLM.exe"],
            folder_names: &["AnythingLLM"],
                    },
        KnownApp {
            key: "kimi",
            name: "Kimi",
            keywords: &["kimi", "moonshot"],
            exe_names: &["Kimi.exe"],
            folder_names: &["Kimi"],
                    },
        KnownApp {
            key: "yuanbao",
            name: "腾讯元宝",
            keywords: &["yuanbao"],
            exe_names: &["Yuanbao.exe"],
            folder_names: &["Yuanbao"],
                    },
        KnownApp {
            key: "tongyi",
            name: "通义",
            keywords: &["tongyi", "qwen"],
            exe_names: &["Tongyi.exe"],
            folder_names: &["Tongyi"],
                    },
        KnownApp {
            key: "zhipu",
            name: "智谱清言",
            keywords: &["chatglm", "zhipu"],
            exe_names: &["ChatGLM.exe", "Zhipu.exe"],
            folder_names: &["ChatGLM", "Zhipu"],
                    },
        KnownApp {
            key: "gemini",
            name: "Gemini",
            keywords: &["gemini"],
            exe_names: &["Gemini.exe"],
            folder_names: &["Gemini"],
                    },
        KnownApp {
            key: "perplexity",
            name: "Perplexity",
            keywords: &["perplexity"],
            exe_names: &["Perplexity.exe"],
            folder_names: &["Perplexity"],
                    },
        KnownApp {
            key: "manus",
            name: "Manus",
            keywords: &["manus"],
            exe_names: &["Manus.exe"],
            folder_names: &["Manus"],
                    },
        KnownApp {
            key: "codex",
            name: "Codex",
            keywords: &["codex"],
            exe_names: &["Codex.exe"],
            folder_names: &["Codex"],
                    },
        KnownApp {
            key: "deepseek",
            name: "DeepSeek",
            keywords: &["deepseek"],
            exe_names: &["DeepSeek.exe"],
            folder_names: &["DeepSeek"],
                    },
    ]
}

fn known_agents() -> &'static [(&'static str, &'static str, &'static [&'static str])] {
    &[
        ("claude", "Claude Code", &["{prompt}"]),
        ("claude-code", "Claude Code", &["{prompt}"]),
        ("codex", "OpenAI Codex", &["{prompt}"]),
        ("gemini", "Gemini CLI", &["-i", "{prompt}"]),
        ("opencode", "OpenCode", &["{prompt}"]),
        ("cursor-agent", "Cursor Agent", &["{prompt}"]),
        ("aider", "Aider", &["--message", "{prompt}"]),
        ("qwen", "Qwen Code", &["{prompt}"]),
        ("kimi", "Kimi CLI", &["{prompt}"]),
        ("iflow", "iFlow CLI", &["{prompt}"]),
        ("droid", "Factory Droid", &["{prompt}"]),
        ("copilot", "GitHub Copilot CLI", &["{prompt}"]),
        ("goose", "Goose", &["{prompt}"]),
        ("crush", "Crush", &["{prompt}"]),
        ("openhands", "OpenHands", &["{prompt}"]),
        ("cline", "Cline", &["{prompt}"]),
        ("roo", "Roo Code", &["{prompt}"]),
        ("amp", "Amp", &["{prompt}"]),
        ("auggie", "Augment CLI", &["{prompt}"]),
        ("plandex", "Plandex", &["{prompt}"]),
        ("continue", "Continue CLI", &["{prompt}"]),
        ("codebuff", "Codebuff", &["{prompt}"]),
        ("doubao", "豆包 CLI", &["{prompt}"]),
    ]
}

fn known_lookup(stem_lower: &str) -> Option<(&'static str, Vec<String>)> {
    known_agents()
        .iter()
        .find(|(key, _, _)| *key == stem_lower)
        .map(|(_, name, args)| (*name, args.iter().map(|s| (*s).to_owned()).collect()))
}

fn looks_like_agent(stem_lower: &str) -> bool {
    if matches!(stem_lower, "ssh-agent" | "prefix-manager" | "mossc-ui") {
        return false;
    }
    if known_lookup(stem_lower).is_some() {
        return true;
    }
    let keywords = [
        "claude", "codex", "gemini", "opencode", "aider", "qwen", "kimi", "doubao", "copilot",
        "goose", "crush", "openhands", "cline", "roo", "auggie", "plandex", "codebuff",
    ];
    if keywords.iter().any(|k| stem_lower.contains(k)) {
        return true;
    }
    stem_lower.ends_with("-agent") || stem_lower.ends_with("_agent") || stem_lower.contains("ai-agent")
}

fn allowed_extension(path: &Path) -> bool {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
    {
        None => true,
        Some(ext) => matches!(ext.as_str(), "exe" | "cmd" | "bat" | "ps1"),
    }
}

fn extension_rank(path: &Path) -> u8 {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("exe") => 0,
        Some("cmd") => 1,
        Some("bat") => 2,
        Some("ps1") => 3,
        None => 4,
        _ => 9,
    }
}

fn prettify(stem: &str) -> String {
    stem.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn candidate_dirs() -> Vec<(PathBuf, &'static str)> {
    let mut dirs: Vec<(PathBuf, &'static str)> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if !dir.as_os_str().is_empty() {
                dirs.push((dir, "PATH"));
            }
        }
    }
    let mut extras: Vec<PathBuf> = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        extras.push(PathBuf::from(&appdata).join("npm"));
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        let home = PathBuf::from(home);
        extras.push(home.join(".local").join("bin"));
        extras.push(home.join(".cargo").join("bin"));
        extras.push(home.join(".bun").join("bin"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        extras.push(local.join("Programs"));
        extras.push(local.join("Microsoft").join("WindowsApps"));
    }
    for dir in extras {
        dirs.push((dir, "安装目录"));
    }
    dirs
}

fn path_id(path: &Path) -> String {
    let lower = path.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let mut h = 0xcbf29ce484222325u64;
    for b in lower.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("cli-{h:016x}")
}


/// 在应用目录内查找已知可执行文件（最多向下两层，限制遍历数量避免卡顿）。
fn find_app_exe(dir: &Path, app: &KnownApp) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let mut queue: VecDeque<(PathBuf, u8)> = VecDeque::new();
    if app.key == "doubao" {
        // 豆包主程序在 app\Doubao.exe，优先于顶层启动器（仅路径发现，启动方式仍完全通用）。
        queue.push_back((dir.join("app"), 0));
    }
    queue.push_back((dir.to_path_buf(), 0));
    let mut visited = 0usize;
    while let Some((current, depth)) = queue.pop_front() {
        visited += 1;
        if visited > 120 {
            break;
        }
        for name in app.exe_names {
            let candidate = current.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if depth >= 2 {
            continue;
        }
        let Ok(rd) = fs::read_dir(&current) else {
            continue;
        };
        let mut subdirs: Vec<PathBuf> = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "resources" | "locales" | "cache" | "node_modules" | "logs" | ".git"
                ) {
                    continue;
                }
                subdirs.push(p);
            }
        }
        subdirs.sort_by_key(|p| {
            // app/bin 目录优先。
            let n = p
                .file_name()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if n == "app" {
                0
            } else if n == "bin" {
                1
            } else {
                2
            }
        });
        for sub in subdirs {
            queue.push_back((sub, depth + 1));
        }
    }
    None
}

fn env_expand(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var = &after[..end];
            if let Some(val) = std::env::var_os(var) {
                out.push_str(&val.to_string_lossy());
            } else {
                out.push('%');
                out.push_str(var);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

fn registry_value_data(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    for marker in ["reg_expand_sz", "reg_sz"] {
        if let Some(pos) = lower.find(marker) {
            let rest = line[pos + marker.len()..].trim();
            if !rest.is_empty() {
                return Some(rest.to_owned());
            }
        }
    }
    None
}

fn value_to_dir(data: &str) -> Option<PathBuf> {
    let mut s = data.trim();
    if s.starts_with('"') {
        if let Some(end) = s[1..].find('"') {
            s = &s[1..1 + end];
        }
    } else if let Some(pos) = s.find(" /").or_else(|| s.find(" -")) {
        s = &s[..pos];
    }
    let mut s = s.trim().to_owned();
    // 图标索引：`"x.exe",0` 或 `x.ico,0`。
    if let Some((head, tail)) = s.rsplit_once(',') {
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            s = head.trim().to_owned();
        }
    }
    let expanded = env_expand(&s);
    let path = PathBuf::from(expanded);
    if path.is_dir() {
        return Some(path);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    if matches!(ext.as_deref(), Some("exe" | "ico" | "dll"))
        && path.parent().is_some()
    {
        return path.parent().map(Path::to_path_buf);
    }
    None
}

#[cfg(windows)]
fn scan_uninstall_registry_lines() -> Vec<String> {
    use std::process::Stdio;
    let roots = [
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    let mut lines = Vec::new();
    for root in roots {
        let mut cmd = crate::platform::hidden_command("reg.exe");
        cmd.args(["query", root, "/s"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let Ok(out) = cmd.output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            if line.trim().is_empty() {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            if lower.contains("displayicon")
                || lower.contains("installlocation")
                || lower.contains("uninstallstring")
            {
                lines.push(line.to_owned());
            }
        }
    }
    lines
}

#[cfg(not(windows))]
fn scan_uninstall_registry_lines() -> Vec<String> {
    Vec::new()
}

static REGISTRY_LINES: OnceLock<Vec<String>> = OnceLock::new();

/// 操作系统卸载注册表中与安装路径相关的值行（进程内缓存；只读）。
fn uninstall_registry_lines() -> &'static [String] {
    REGISTRY_LINES.get_or_init(scan_uninstall_registry_lines)
}

fn install_base_dirs(root: &Path) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    // 便携版 Agent：数据根下的 agents/、apps/。
    bases.push(root.join("agents"));
    bases.push(root.join("apps"));
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        bases.push(PathBuf::from(pf));
    }
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        bases.push(PathBuf::from(pf86));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        bases.push(PathBuf::from(&local).join("Programs"));
        bases.push(PathBuf::from(local));
    }
    if let Some(roaming) = std::env::var_os("APPDATA") {
        bases.push(PathBuf::from(roaming));
    }
    // 各磁盘根目录（例如 D:\Doubao）。
    for c in b'C'..=b'Z' {
        let drive = format!("{}:\\", c as char);
        let p = Path::new(&drive);
        if p.is_dir() {
            bases.push(p.to_path_buf());
        }
    }
    bases
}

fn gui_agent_choice(app: &KnownApp, exe: &Path, portable: bool) -> DiscoveredAgent {
    let parent = exe
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let origin = if portable {
        format!("数据目录 agents · {parent}")
    } else {
        format!("已安装应用 · {parent}")
    };
    DiscoveredAgent {
        choice: AgentChoice {
            id: format!("app-{}", app.key),
            name: app.name.to_owned(),
            command: exe.display().to_string(),
            origin,
            kind: AgentKind::Application,
        },
        // 所有桌面 Agent 统一只唤醒程序本身；提示词走通用剪贴板交接，不依赖厂商私有深链。
        launch: AgentLaunch::Application,
    }
}

fn discover_gui_agents(root: &Path) -> Vec<DiscoveredAgent> {
    let apps = known_apps();
    let mut found: Vec<DiscoveredAgent> = Vec::new();
    let push_unique = |agent: DiscoveredAgent, found: &mut Vec<DiscoveredAgent>| {
        if !found.iter().any(|f| f.choice.id == agent.choice.id) {
            found.push(agent);
        }
    };

    // 1) 数据根下的便携版 Agent 优先。
    for app in &apps {
        let mut hit: Option<PathBuf> = None;
        for base in [root.join("agents"), root.join("apps")] {
            if !base.is_dir() {
                continue;
            }
            for folder in app.folder_names {
                if let Some(exe) = find_app_exe(&base.join(folder), app) {
                    hit = Some(exe);
                    break;
                }
            }
            // 也允许直接把可执行文件放在 agents/ 或 apps/ 下（例如 agents/Chatbox.exe）。
            if hit.is_none() {
                for name in app.exe_names {
                    let p = base.join(name);
                    if p.is_file() {
                        hit = Some(p);
                        break;
                    }
                }
            }
            if hit.is_some() {
                break;
            }
        }
        if let Some(exe) = hit {
            push_unique(gui_agent_choice(app, &exe, true), &mut found);
        }
    }

    // 2) Windows 卸载注册表：读取 DisplayIcon / InstallLocation / UninstallString 中的安装目录。
    let reg_lines = uninstall_registry_lines();
    let bases = install_base_dirs(root);
    for app in &apps {
        if found.iter().any(|f| f.choice.id == format!("app-{}", app.key)) {
            continue;
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        for line in reg_lines {
            let lower = line.to_ascii_lowercase();
            if !app.keywords.iter().any(|k| lower.contains(&k.to_ascii_lowercase())) {
                continue;
            }
            if let Some(data) = registry_value_data(line) {
                if let Some(dir) = value_to_dir(&data) {
                    dirs.push(dir);
                }
            }
        }
        if let Some(exe) = dirs.iter().find_map(|d| find_app_exe(d, app)) {
            push_unique(gui_agent_choice(app, &exe, false), &mut found);
            continue;
        }
        // 3) 常见安装目录：<盘符>\<应用目录>、Program Files、%LOCALAPPDATA%\Programs 等。
        let mut hit: Option<PathBuf> = None;
        'outer: for base in &bases {
            for folder in app.folder_names {
                if let Some(exe) = find_app_exe(&base.join(folder), app) {
                    hit = Some(exe);
                    break 'outer;
                }
            }
        }
        if let Some(exe) = hit {
            push_unique(gui_agent_choice(app, &exe, false), &mut found);
        }
    }
    found
}

fn discover_cli_agents(excluded_paths: &[String]) -> Vec<DiscoveredAgent> {
    // 同一目录下同名多扩展（claude.cmd 与 claude.exe）只保留优先级最高者。
    let mut best: BTreeMap<String, (u8, DiscoveredAgent)> = BTreeMap::new();
    let windir_lower = std::env::var("WINDIR")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .replace('/', "\\")
        .to_ascii_lowercase();
    for (dir, source) in candidate_dirs() {
        let dir_lower = dir.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
        // 系统目录不包含用户安装的 Agent CLI；跳过以免枚举数千个系统文件拖慢弹窗。
        if source == "PATH" && (dir_lower == windir_lower || dir_lower.starts_with(&format!("{windir_lower}\\"))) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            // `DirEntry::file_type` 在 Windows 上直接使用目录枚举结果，避免对每个文件额外发起系统调用。
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            if !allowed_extension(&path) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let stem_lower = stem.to_ascii_lowercase();
            if !looks_like_agent(&stem_lower) {
                continue;
            }
            let path_str = path.display().to_string();
            let norm = path_str.replace('\\', "/").to_ascii_lowercase();
            if excluded_paths.iter().any(|p| p == &norm) {
                continue;
            }
            let rank = extension_rank(&path);
            let key = format!(
                "{}::{}",
                dir.to_string_lossy().to_ascii_lowercase(),
                stem_lower
            );
            if let Some((old_rank, _)) = best.get(&key) {
                if *old_rank <= rank {
                    continue;
                }
            }
            let (name, prompt_args) = match known_lookup(&stem_lower) {
                Some((name, args)) => (name.to_owned(), args),
                None => (prettify(stem), vec!["{prompt}".to_owned()]),
            };
            let parent = path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let choice = AgentChoice {
                id: path_id(&path),
                name,
                command: path_str,
                origin: format!("{source} · {parent}"),
                kind: AgentKind::Cli,
            };
            best.insert(
                key,
                (
                    rank,
                    DiscoveredAgent {
                        choice,
                        launch: AgentLaunch::Cli { prompt_args },
                    },
                ),
            );
        }
    }
    let mut agents: Vec<DiscoveredAgent> = best.into_values().map(|(_, a)| a).collect();
    agents.sort_by(|a, b| {
        a.choice
            .name
            .to_ascii_lowercase()
            .cmp(&b.choice.name.to_ascii_lowercase())
            .then(a.choice.command.cmp(&b.choice.command))
    });
    agents.truncate(48);
    agents
}

/// 扫描本机外部 Agent：先列出已安装的桌面 Agent 软件，再列出发现的 CLI Agent。
pub fn discover_agents(root: &Path) -> Vec<DiscoveredAgent> {
    let mut result = discover_gui_agents(root);
    let excluded: Vec<String> = result
        .iter()
        .map(|a| a.choice.command.replace('\\', "/").to_ascii_lowercase())
        .collect();
    result.extend(discover_cli_agents(&excluded));
    result
}

/// 仅返回可展示列表（去掉内部启动参数）。
pub fn discover_agent_choices(root: &Path) -> Vec<AgentChoice> {
    discover_agents(root)
        .into_iter()
        .map(|a| a.choice)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn external_gui_agent_is_detected_without_builtin_placeholder() {
        let root = std::env::temp_dir().join(format!(
            "mossc-agent-discovery-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = mossc_vfs::remove_tree_fast(&root);
        let exe = root.join("agents/Doubao/app/Doubao.exe");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"fake").unwrap();
        let list = discover_agents(&root);
        let doubao = list
            .iter()
            .find(|a| a.choice.id == "app-doubao")
            .expect("应发现豆包桌面端");
        assert_eq!(doubao.choice.kind, AgentKind::Application);
        assert!(doubao.choice.command.contains("agents"));
        // 通用接入：豆包同样只按普通桌面程序唤醒，不再绑定私有深链。
        assert!(matches!(doubao.launch, AgentLaunch::Application));
        assert!(list.iter().all(|a| !a.choice.id.contains("builtin")));
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn known_catalog_and_heuristic_match_expected_names() {
        assert_eq!(known_lookup("claude").unwrap().0, "Claude Code");
        assert_eq!(known_lookup("opencode").unwrap().0, "OpenCode");
        assert!(looks_like_agent("claude"));
        assert!(looks_like_agent("my-agent"));
        assert!(!looks_like_agent("ssh-agent"));
        assert!(!looks_like_agent("prefix-manager"));
    }

    }