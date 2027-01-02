//! 轻量读取 MOSSC 数据根下的 `settings.toml`（只读、零外部依赖）。
//!
//! 仅解析顶层 `key = value` 的简单标量；遇到无法识别的行直接忽略，保证向前兼容。

use std::path::Path;

/// 启动器级设置（白名单字段）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LauncherSettings {
    pub version: Option<u32>,
    pub profile: String,
    pub executable: String,
    pub mods_dir: String,
    pub overwrite_dir: String,
    pub instance_ini: String,
}

/// 解析 `settings.toml` 文本（只读顶层标量）。
pub fn parse(text: &str) -> LauncherSettings {
    let mut s = LauncherSettings::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            // 只解析顶层标量：遇到第一个 [section] 即停止
            break;
        }
        let Some((key, raw_value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let value = parse_scalar(raw_value.trim());
        match key {
            "version" => s.version = value.parse::<u32>().ok(),
            "profile" => s.profile = value,
            "executable" => s.executable = value,
            "mods_dir" => s.mods_dir = value,
            "overwrite_dir" => s.overwrite_dir = value,
            "instance_ini" => s.instance_ini = value,
            _ => {}
        }
    }
    s
}

fn parse_scalar(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => out.push(other),
                    None => break,
                },
                '"' => break,
                other => out.push(other),
            }
        }
        out
    } else if let Some(rest) = raw.strip_prefix('\'') {
        match rest.find('\'') {
            Some(end) => rest[..end].to_owned(),
            None => rest.to_owned(),
        }
    } else {
        // 去掉行尾注释
        let v = raw.split('#').next().unwrap_or(raw).trim();
        v.to_owned()
    }
}

/// 读取 `<root>/settings.toml`；文件缺失或不可读时返回默认设置（不视为致命错误）。
pub fn load(root: &Path) -> (LauncherSettings, Option<String>) {
    let path = root.join("settings.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => (parse(&text), None),
        Err(e) => (LauncherSettings::default(), Some(format!("读取 {} 失败：{e}", path.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_sample() {
        let text = "version=1\nprofile=\"\"\nexecutable=\"Pandora\"\nmods_dir=\"\"\noverwrite_dir=\"\"\ninstance_ini=\"\"\n";
        let s = parse(text);
        assert_eq!(s.version, Some(1));
        assert_eq!(s.profile, "");
        assert_eq!(s.executable, "Pandora");
        assert_eq!(s.mods_dir, "");
        assert_eq!(s.overwrite_dir, "");
        assert_eq!(s.instance_ini, "");
    }

    #[test]
    fn parses_quoted_paths_comments_and_unknown_keys() {
        let text = "# c\nversion = 2\nprofile = \"UK\"\nmods_dir = 'F:\\Mod\\mods' # x\ninstance_ini = \"F:/a b/MOSSC.ini\"\nunknown_key = 42\n[section]\nprofile = \"ignored\"\n";
        let s = parse(text);
        assert_eq!(s.version, Some(2));
        assert_eq!(s.profile, "UK");
        assert_eq!(s.mods_dir, "F:\\Mod\\mods");
        assert_eq!(s.instance_ini, "F:/a b/MOSSC.ini");
        assert_eq!(s.executable, "");
    }
}