//! 主题与语言选择项的标签/代码互转（内置选项 + 已安装扩展包）。

use super::*;

/// 主题指纹：主题代码 + 主题包数量 + 当前选中外部主题的包内容规模；未变化时无需重刷全局 Theme。
pub(super) fn theme_fingerprint(code: &str, packages: &[ThemePackageInfo]) -> String {
    let detail = packages
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(code))
        .map(|p| format!("{}:{}:{}", p.id, p.name, p.colors.len()))
        .unwrap_or_default();
    format!("{code}|{}|{detail}", packages.len())
}

/// 语言指纹：语言代码 + 语言包数量 + 当前选中外部语言包的词条数。
pub(super) fn language_fingerprint(code: &str, packages: &[LanguagePackageInfo]) -> String {
    let detail = packages
        .iter()
        .find(|p| p.id.eq_ignore_ascii_case(code) || p.name.trim() == code)
        .map(|p| format!("{}:{}:{}", p.id, p.name, p.translations.len()))
        .unwrap_or_default();
    format!("{code}|{}|{detail}", packages.len())
}

/// 设置面板主题下拉项：白底蓝/紫/红/绿 + 深色 + 已安装外部主题包。
pub(crate) fn theme_select_items(themes: &[ThemePackageInfo]) -> Vec<String> {
    let mut items = vec![
        tr("蓝色").to_string(),
        tr("紫色").to_string(),
        tr("红色").to_string(),
        tr("绿色").to_string(),
        tr("深色").to_string(),
    ];
    items.extend(themes.iter().map(|t| t.name.clone()));
    items
}

/// 设置面板语言下拉项：默认“跟随系统”（自动检测系统显示语言），以及已安装的外部语言包。
/// 软件启动时会自动选择与系统语言匹配的语言；不在支持范围时回退 English。
pub(crate) fn language_select_items(languages: &[LanguagePackageInfo]) -> Vec<String> {
    let mut items = vec![tr("跟随系统")];
    items.extend(languages.iter().map(|l| l.name.clone()));
    items
}

/// 主题代码 → 下拉显示文案。
pub(crate) fn theme_label_for_code(code: &str, themes: &[ThemePackageInfo]) -> String {
    match code {
        "blue" | "light" => tr("蓝色"),
        "purple" => tr("紫色"),
        "red" => tr("红色"),
        "green" => tr("绿色"),
        "dark" => tr("深色"),
        id => themes
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.clone())
            .unwrap_or_else(|| tr("蓝色")),
    }
}

/// 语言代码 → 下拉显示文案。
pub(crate) fn language_label_for_code(
    code: &str,
    languages: &[LanguagePackageInfo],
) -> String {
    match code {
        // 语言默认跟随系统；兼容旧值：实际生效的中文/英文在界面上也归入“跟随系统”。
        "auto" | "zh-CN" | "en-US" => tr("跟随系统"),
        id => languages
            .iter()
            .find(|l| l.id == id)
            .map(|l| l.name.clone())
            .unwrap_or_else(|| tr("跟随系统")),
    }
}

/// 按内置固定顺序把下拉索引换算为主题代码，避免外部语言包翻译主题名称后无法识别而回退默认蓝色。
pub(crate) fn theme_code_from_index(index: usize, themes: &[ThemePackageInfo]) -> Option<String> {
    match index {
        0 => Some("blue".into()),
        1 => Some("purple".into()),
        2 => Some("red".into()),
        3 => Some("green".into()),
        4 => Some("dark".into()),
        i => themes.get(i.saturating_sub(5)).map(|t| t.id.clone()),
    }
}

/// 按内置固定顺序把下拉索引换算为语言设置值（0 = 跟随系统，之后为已安装语言包）。
pub(crate) fn language_code_from_index(
    index: usize,
    languages: &[LanguagePackageInfo],
) -> Option<String> {
    match index {
        0 => Some("auto".into()),
        i => languages.get(i.saturating_sub(1)).map(|l| l.id.clone()),
    }
}

/// 下拉显示文案 → 主题代码（内置或已安装外部主题 id）。
pub(crate) fn theme_code_from_label(label: &str, themes: &[ThemePackageInfo]) -> String {
    let label = label.trim();
    if matches!(label, "深色" | "Dark" | "dark") {
        return "dark".into();
    }
    if matches!(label, "蓝色" | "Blue" | "blue" | "浅色" | "Light" | "light") {
        return "blue".into();
    }
    if matches!(label, "紫色" | "Purple" | "purple") {
        return "purple".into();
    }
    if matches!(label, "红色" | "Red" | "red") {
        return "red".into();
    }
    if matches!(label, "绿色" | "Green" | "green") {
        return "green".into();
    }
    themes
        .iter()
        .find(|t| t.name.trim() == label || t.id == label)
        .map(|t| t.id.clone())
        .unwrap_or_else(|| "blue".into())
}

/// 下拉显示文案 → 语言代码（内置或已安装外部语言 id）。
pub(crate) fn language_code_from_label(
    label: &str,
    languages: &[LanguagePackageInfo],
) -> String {
    let label = label.trim();
    if matches!(label, "auto" | "跟随系统" | "Follow system" | "System") {
        return "auto".into();
    }
    // 兼容旧版内置语言值：统一交给“跟随系统”。
    if matches!(label, "美式英语" | "American English" | "English (US)" | "en-US" | "en") {
        return "auto".into();
    }
    if matches!(label, "简体中文" | "Simplified Chinese" | "zh-CN" | "zh" | "中文") {
        return "auto".into();
    }
    languages
        .iter()
        .find(|l| l.name.trim() == label || l.id == label)
        .map(|l| l.id.clone())
        .unwrap_or_else(|| "auto".into())
}
