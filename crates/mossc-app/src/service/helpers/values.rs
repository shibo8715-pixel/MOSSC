//! 基础值工具：并行映射、主题/语言归一化、时间、文件大小与版本比较。

use super::super::*;

/// 小规模并行映射（最多 `MAX_SCAN_THREADS` 线程），结果顺序与输入一致。
pub fn parallel_map<T, R>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    if items.is_empty() {
        return Vec::new();
    }
    if items.len() == 1 {
        return vec![f(&items[0])];
    }
    let next = AtomicUsize::new(0);
    let workers = items.len().min(MAX_SCAN_THREADS);
    let f_ref = &f;
    let results: Vec<(usize, R)> = std::thread::scope(|scope| {
        let (tx, rx) = mpsc::channel::<(usize, R)>();
        for _ in 0..workers {
            let tx = tx.clone();
            let next = &next;
            scope.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= items.len() {
                    break;
                }
                let value = f_ref(&items[i]);
                if tx.send((i, value)).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        rx.iter().collect()
    });
    let mut slots: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (i, value) in results {
        slots[i] = Some(value);
    }
    slots
        .into_iter()
        .map(|slot| slot.expect("parallel_map 应返回全部结果"))
        .collect()
}

/// N 网《上古卷轴 5：特别版》模组主页。
pub const NEXUS_SKYRIM_SE_URL: &str = "https://www.nexusmods.com/skyrimspecialedition";

/// N 网账户设置页（API Key 管理）。
pub const NEXUS_API_PAGE_URL: &str = "https://www.nexusmods.com/users/myaccount?tab=api";

pub fn normalize_theme_value(
    raw: &str,
    themes: &[ThemePackageInfo],
) -> Result<String, AppError> {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "blue" | "蓝色" | "蓝色主题" | "light" | "浅色" | "浅色亚克力" | "" => {
            return Ok("blue".into())
        }
        "purple" | "紫色" | "紫色主题" => return Ok("purple".into()),
        "red" | "红色" | "红色主题" => return Ok("red".into()),
        "green" | "绿色" | "绿色主题" => return Ok("green".into()),
        "dark" | "深色" | "深色亚克力" => return Ok("dark".into()),
        _ => {}
    }
    if let Some(t) = themes.iter().find(|t| {
        t.id.eq_ignore_ascii_case(trimmed) || t.name.trim() == trimmed
    }) {
        return Ok(t.id.clone());
    }
    let installed = if themes.is_empty() {
        String::new()
    } else {
        format!(
            "；已安装主题：{}",
            themes
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>()
                .join("、")
        )
    };
    Err(AppError(format!(
        "不支持的主题“{}”：可选 blue（蓝色）、purple（紫色）、red（红色）、green（绿色）、dark（深色）或已安装主题包{installed}",
        trimmed.to_ascii_lowercase()
    )))
}

pub fn normalize_language_value(
    raw: &str,
    languages: &[LanguagePackageInfo],
) -> Result<String, AppError> {
    let trimmed = raw.trim();
    // 跟随系统：保存为 `auto`；旧版内置值（zh-CN / en-US / 中文名）也迁移为跟随系统。
    match trimmed.to_ascii_lowercase().replace('_', "-").as_str() {
        "auto" | "system" | "跟随系统" | "" | "zh-cn" | "zh" | "中文" | "简体中文" | "en-us"
        | "en" | "english" | "英语" | "美式英语" | "american english" => {
            return Ok("auto".into());
        }
        _ => {}
    }
    if let Some(l) = languages.iter().find(|l| {
        l.id.eq_ignore_ascii_case(trimmed)
            || l.id.eq_ignore_ascii_case(&trimmed.replace('_', "-"))
            || l.name.trim() == trimmed
    }) {
        return Ok(l.id.clone());
    }
    let installed = if languages.is_empty() {
        String::new()
    } else {
        format!(
            "；已安装语言包：{}",
            languages
                .iter()
                .map(|l| l.id.as_str())
                .collect::<Vec<_>>()
                .join("、")
        )
    };
    Err(AppError(format!(
        "不支持的语言“{}”：可选“跟随系统”或已安装语言包{installed}",
        trimmed.to_ascii_lowercase().replace('_', "-")
    )))
}

/// 跟随系统显示语言自动选择：中文 → 简体中文，俄语 → 已安装的俄语包（未安装则回退英语），
/// 英语及三种语言之外的所有语言 → 美式英语。
pub fn auto_ui_language(languages: &[LanguagePackageInfo]) -> String {
    match mossc_vfs::system_language_hint() {
        "zh-CN" => "zh-CN".into(),
        "ru-RU" => languages
            .iter()
            .find(|l| {
                l.id.eq_ignore_ascii_case("ru-RU")
                    || l.id.to_ascii_lowercase().starts_with("ru")
                    || l.name.to_lowercase().contains("русск")
            })
            .map(|l| l.id.clone())
            .unwrap_or_else(|| "en-US".into()),
        _ => "en-US".into(),
    }
}

/// 把设置中的语言值（`auto` 或外部语言包 id）解析为本次实际生效的语言代码。
pub fn effective_language_from_setting(raw: &str, languages: &[LanguagePackageInfo]) -> String {
    match normalize_language_value(raw, languages) {
        Ok(setting) if setting == "auto" => auto_ui_language(languages),
        Ok(setting) => setting,
        Err(_) => auto_ui_language(languages),
    }
}

pub fn now_unix_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn fwd(p: &Path) -> String {
    normalize_windows_path_str(&p.to_string_lossy())
}

pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_utc_compact() -> String {
    UtcDateTime::from_unix_seconds(now_unix_secs()).format_compact()
}

pub fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

pub fn unix_seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn normalize_version_for_compare(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .replace(' ', "")
        .to_ascii_lowercase();
    while let Some(stripped) = s.strip_suffix(".0") {
        s = stripped.to_owned();
    }
    s
}

/// 比较本地版本与 N 网最新版本（忽略大小写、前导 v 与尾部 .0，按自然数字段比较）。
pub fn versions_match(local: &str, latest: &str) -> bool {
    match mossc_core::version::compare_versions(local, latest) {
        Some(std::cmp::Ordering::Equal) => true,
        Some(_) => false,
        None => normalize_version_for_compare(local) == normalize_version_for_compare(latest),
    }
}

/// 本地版本是否确实落后于最新版本（本地更高或等价都不算过期）。
pub fn mod_version_is_outdated(local: &str, latest: &str) -> bool {
    match mossc_core::version::compare_versions(local, latest) {
        Some(std::cmp::Ordering::Less) => true,
        Some(_) => false,
        None => !versions_match(local, latest),
    }
}
