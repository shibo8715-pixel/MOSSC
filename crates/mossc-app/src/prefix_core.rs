//! Prefix Manager 核心逻辑（供 Rust 原生工具插件 `prefix-manager` 复用，也可独立单元测试）。
//! 纯数据解析 / 计划计算 / 检查 / 读写 MOSSC 档案 `modlist.txt` 与模组文件夹。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SEP_SUFFIX: &str = "_separator";
const SKIP_LETTERS: &str = "DIO";
const DIGITS: usize = 2;
const STEP: u32 = 1;
const NAME_UNPREFIXED: bool = true;
const TMP_PREFIX: &str = "__PM_TMP_";
// ═══════════════════════════ 纯数据逻辑 ═══════════════════════════

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub cat: String,
    pub num: Option<u32>,
    pub base: String,
    pub is_sep: bool,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub letter: String,
    pub label: String,
    pub sep: Option<Entry>,
    pub items: Vec<Entry>,
}

pub fn is_separator_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(SEP_SUFFIX)
}

pub fn available_letters() -> Vec<char> {
    ('A'..='Z').filter(|c| !SKIP_LETTERS.contains(*c)).collect()
}

/// 去掉旧写法前缀：【前置】01-、[Tag]01-、(Tag)01-、01-。
pub fn strip_legacy(name: &str) -> String {
    let mut out = name.to_owned();
    loop {
        let before = out.clone();
        let trimmed = out.trim_start();
        let mut stripped = None;
        for (open, close) in [('【', '】'), ('[', ']'), ('(', ')')] {
            if let Some(first) = trimmed.chars().next() {
                if first == open {
                    if let Some(pos) = trimmed.find(close) {
                        let mut rest = &trimmed[pos + close.len_utf8()..];
                        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
                        if (1..=4).contains(&digits) {
                            rest = &rest[digits..];
                            if rest.starts_with('-') {
                                rest = &rest[1..];
                            }
                        }
                        stripped = Some(rest.to_owned());
                        break;
                    }
                }
            }
        }
        if stripped.is_none() {
            let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
            if (2..=4).contains(&digits) && trimmed[digits..].starts_with('-') {
                stripped = Some(trimmed[digits + 1..].to_owned());
            }
        }
        if let Some(s) = stripped {
            out = s;
            if out.trim().is_empty() {
                out = before;
                break;
            }
        } else {
            break;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        name.to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn parse_entry(name: &str) -> Entry {
    let is_sep = is_separator_name(name);
    let bytes = name.as_bytes();
    if bytes.len() >= 5 && bytes[0].is_ascii_uppercase() && bytes[1..].starts_with(b"-") {
        // 不匹配（数字至少 2 位），继续通用解析
    }
    let mut parsed: Option<(&str, u32, &str)> = None;
    if bytes.len() >= 5 && bytes[0].is_ascii_uppercase() {
        let digits = bytes[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if (2..=4).contains(&digits)
            && bytes.get(1 + digits) == Some(&b'-')
            && bytes.len() > 1 + digits + 1
        {
            let cat = &name[..1];
            let num = name[1..1 + digits].parse::<u32>().ok();
            let base = &name[1 + digits + 1..];
            if let Some(num) = num {
                parsed = Some((cat, num, base));
            }
        }
    }
    match parsed {
        Some((cat, num, base)) => Entry {
            name: name.to_owned(),
            cat: cat.to_owned(),
            num: Some(num),
            base: strip_legacy(base),
            is_sep,
        },
        None => Entry {
            name: name.to_owned(),
            cat: String::new(),
            num: None,
            base: strip_legacy(name),
            is_sep,
        },
    }
}

pub fn sep_label(entry: &Entry) -> String {
    let b = &entry.base;
    if is_separator_name(b) {
        b[..b.len().saturating_sub(SEP_SUFFIX.len())].to_owned()
    } else {
        b.clone()
    }
}

pub fn build_blocks(order: &[String]) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    for name in order {
        let e = parse_entry(name);
        if e.is_sep {
            blocks.push(Block {
                letter: e.cat.clone(),
                label: sep_label(&e),
                sep: Some(e),
                items: Vec::new(),
            });
        } else {
            if blocks.is_empty() {
                blocks.push(Block {
                    letter: String::new(),
                    label: "(未分类)".to_owned(),
                    sep: None,
                    items: Vec::new(),
                });
            }
            if let Some(cur) = blocks.last_mut() {
                if cur.sep.is_none() && cur.letter.is_empty() && cur.label == "(未分类)" {
                    cur.items.push(e);
                } else {
                    cur.items.push(e);
                }
            }
        }
    }
    blocks
}

pub fn compute_plan(
    blocks: &[Block],
    reletter: bool,
    renumber: bool,
) -> Result<(Vec<(String, String)>, Vec<String>), String> {
    let letters = available_letters();
    if reletter && blocks.len() > letters.len() {
        return Err(format!(
            "类别数量 {} 超过可用字母 {} 个",
            blocks.len(),
            letters.len()
        ));
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut order: Vec<String> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let letter = if reletter {
            letters.get(i).copied().unwrap_or('Z')
        } else if !b.letter.is_empty() {
            b.letter.chars().next().unwrap_or('Z')
        } else {
            letters.get(i).copied().unwrap_or('Z')
        };
        if let Some(sep) = &b.sep {
            let new_sep = format!(
                "{letter}{:0width$}-{}{}",
                0,
                b.label,
                SEP_SUFFIX,
                width = DIGITS
            );
            pairs.push((sep.name.clone(), new_sep.clone()));
            order.push(new_sep);
        }
        let mut seq: u32 = if b.sep.is_some() { 1 } else { 0 };
        for e in &b.items {
            let new_name = if renumber && e.cat.is_empty() && !NAME_UNPREFIXED {
                e.name.clone()
            } else if renumber {
                let n = format!(
                    "{letter}{:0width$}-{}",
                    seq * STEP,
                    e.base,
                    width = DIGITS
                );
                seq += 1;
                n
            } else if !e.cat.is_empty() {
                let num = e.num.unwrap_or(0);
                format!("{letter}{:0width$}-{}", num, e.base, width = DIGITS)
            } else {
                e.name.clone()
            };
            pairs.push((e.name.clone(), new_name.clone()));
            order.push(new_name);
        }
    }
    Ok((pairs, order))
}

pub fn scan_issues(blocks: &[Block]) -> Vec<String> {
    let mut issues = Vec::new();
    let letters: Vec<char> = blocks
        .iter()
        .filter_map(|b| b.letter.chars().next())
        .collect();
    let avail = available_letters();
    let expect: Vec<char> = if letters.len() <= avail.len() {
        avail[..letters.len()].to_vec()
    } else {
        letters.clone()
    };
    if letters != expect {
        let a: String = letters.iter().collect();
        let e: String = expect.iter().collect();
        issues.push(format!("类别字母没有按顺序连续分配：当前 {a}，应为 {e}"));
    }
    for b in blocks {
        let tag = format!(
            "{} · {}",
            if b.letter.is_empty() { "·" } else { &b.letter },
            b.label
        );
        if let Some(sep) = &b.sep {
            let letter = if b.letter.is_empty() {
                "?".to_owned()
            } else {
                b.letter.clone()
            };
            let want = format!(
                "{letter}{:0width$}-{}{}",
                0,
                b.label,
                SEP_SUFFIX,
                width = DIGITS
            );
            if sep.name != want {
                issues.push(format!(
                    "[{tag}] separator 名字不规范：{}（应为 {want}）",
                    sep.name
                ));
            }
        }
        let mut nums: Vec<u32> = Vec::new();
        for e in &b.items {
            if e.cat.is_empty() {
                if NAME_UNPREFIXED {
                    issues.push(format!("[{tag}] 无前缀：{}", e.name));
                }
            } else if e.cat != b.letter {
                issues.push(format!("[{tag}] 字母与类别不符：{}", e.name));
            } else if let Some(n) = e.num {
                nums.push(n);
            }
        }
        if !nums.is_empty() {
            let mut counts: HashMap<u32, usize> = HashMap::new();
            for n in &nums {
                *counts.entry(*n).or_insert(0) += 1;
            }
            let mut dup: Vec<u32> = counts.into_iter().filter(|(_, c)| *c > 1).map(|(n, _)| n).collect();
            dup.sort();
            if !dup.is_empty() {
                issues.push(format!(
                    "[{tag}] 序号重复：{}",
                    dup.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")
                ));
            }
            let mut sorted = nums.clone();
            sorted.sort();
            if nums != sorted {
                issues.push(format!("[{tag}] 序号与列表顺序不一致"));
            }
            let mut want = Vec::new();
            for i in 0..nums.len() {
                want.push((i as u32 + if b.sep.is_some() { 1 } else { 0 }) * STEP);
            }
            if nums != want {
                let shown: Vec<String> = nums.iter().map(|n| n.to_string()).collect();
                issues.push(format!("[{tag}] 序号不连续：{}", shown.join(", ")));
            }
        }
    }
    issues
}

// ═══════════════════════════ 档案读写与应用 ═══════════════════════════

#[derive(Clone, Debug)]
pub struct DisplayEntry {
    pub name: String,
    enabled: bool,
    pub is_sep: bool,
}

#[derive(Clone, Debug)]
pub struct ProfileModel {
    pub mods_dir: PathBuf,
    pub profile_dir: PathBuf,
    pub header: Vec<String>,
    pub unmanaged: Vec<String>,
    /// 界面从上到下（低优先级 → 高优先级）：分组符 + 启停模组。
    pub entries_display: Vec<DisplayEntry>,
}

pub fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub fn default_undo_path() -> PathBuf {
    if let Ok(dir) = std::env::var("MOSSC_PLUGIN_DIR") {
        let dir = PathBuf::from(dir);
        if !dir.as_os_str().is_empty() {
            return dir.join("prefix_manager_undo.txt");
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("prefix_manager_undo.txt")))
        .unwrap_or_else(|| PathBuf::from("prefix_manager_undo.txt"))
}

impl ProfileModel {
    pub fn empty(mods_dir: PathBuf, profile_dir: PathBuf) -> Self {
        Self {
            mods_dir,
            profile_dir,
            header: vec!["# This file was automatically generated by Mod Organizer.".to_owned()],
            unmanaged: Vec::new(),
            entries_display: Vec::new(),
        }
    }

    pub fn modlist_path(&self) -> PathBuf {
        self.profile_dir.join("modlist.txt")
    }

    pub fn load(mods_dir: PathBuf, profile_dir: PathBuf) -> Result<Self, String> {
        let path = profile_dir.join("modlist.txt");
        if !path.is_file() {
            return Err(format!(
                "找不到 modlist.txt：{}\n请确认当前档案已配置，且通过 MOSSC“执行插件”启动。",
                path.display()
            ));
        }
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let mut header = Vec::new();
        let mut unmanaged = Vec::new();
        let mut file_entries: Vec<DisplayEntry> = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                header.push(line.to_owned());
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix('*') {
                unmanaged.push(format!("*{}", rest.trim()));
                continue;
            }
            let mut chars = trimmed.chars();
            let sign = chars.next();
            if sign == Some('+') || sign == Some('-') {
                let name = chars.as_str().trim().to_owned();
                if name.is_empty() {
                    continue;
                }
                let is_sep = is_separator_name(&name);
                file_entries.push(DisplayEntry {
                    name,
                    enabled: sign == Some('+'),
                    is_sep,
                });
            }
        }
        let mut entries_display = file_entries;
        entries_display.reverse();
        // 只保留真实存在的模组目录与分组符（避免误改不存在目录的条目）。
        entries_display.retain(|e| {
            e.is_sep || mods_dir.join(&e.name).is_dir()
        });
        if header.is_empty() {
            header.push("# This file was automatically generated by Mod Organizer.".to_owned());
        }
        Ok(Self {
            mods_dir,
            profile_dir,
            header,
            unmanaged,
            entries_display,
        })
    }

    pub fn current_order(&self) -> Vec<String> {
        self.entries_display.iter().map(|e| e.name.clone()).collect()
    }

    pub fn enabled_map(&self) -> HashMap<String, bool> {
        self.entries_display
            .iter()
            .filter(|e| !e.is_sep)
            .map(|e| (e.name.clone(), e.enabled))
            .collect()
    }

    pub fn write_modlist(
        &self,
        order: &[String],
        enabled_final: &HashMap<String, bool>,
    ) -> Result<(), String> {
        let path = self.modlist_path();
        let mut lines: Vec<String> = Vec::new();
        for h in &self.header {
            lines.push(h.clone());
        }
        // 文件中高优先级在上，界面顺序反向写入。
        for name in order.iter().rev() {
            if is_separator_name(name) {
                lines.push(format!("-{name}"));
            } else {
                let enabled = enabled_final.get(name).copied().unwrap_or(true);
                lines.push(format!("{}{}", if enabled { '+' } else { '-' }, name));
            }
        }
        for u in &self.unmanaged {
            lines.push(u.clone());
        }
        let mut content = lines.join("\r\n");
        content.push_str("\r\n");
        let tmp = path.with_extension("txt.pm_tmp");
        fs::write(&tmp, content.as_bytes())
            .map_err(|e| format!("写入临时 modlist 失败：{e}"))?;
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            fs::write(&path, content.as_bytes())
                .map_err(|e2| format!("写入 modlist.txt 失败：{e2}（重命名临时文件：{e}）"))?;
        }
        Ok(())
    }

    pub fn backup(&self) -> Option<String> {
        let src = self.modlist_path();
        let bytes = fs::read(&src).ok()?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let dst = self
            .profile_dir
            .join(format!("modlist.txt.prefixmanager_{millis}.bak"));
        fs::write(&dst, bytes).ok()?;
        dst.file_name().map(|n| n.to_string_lossy().to_string())
    }
}

pub fn save_undo_file(
    path: &Path,
    pairs: &[(String, String)],
    order_before: &[String],
) -> Result<(), String> {
    let mut out = String::from("PM_UNDO_V1\n");
    for n in order_before {
        out.push_str(&format!("B\t{n}\n"));
    }
    for (o, n) in pairs {
        out.push_str(&format!("P\t{o}\t{n}\n"));
    }
    fs::write(path, out).map_err(|e| format!("写入撤销记录失败：{e}"))
}

pub fn load_undo_file(path: &Path) -> Result<(Vec<(String, String)>, Vec<String>), String> {
    let text = fs::read_to_string(path).map_err(|_| "没有可撤销的操作记录。".to_owned())?;
    let mut pairs = Vec::new();
    let mut order = Vec::new();
    for line in text.lines() {
        if line == "PM_UNDO_V1" {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        match parts.next() {
            Some("B") => {
                if let Some(n) = parts.next() {
                    order.push(n.to_owned());
                }
            }
            Some("P") => {
                if let (Some(o), Some(n)) = (parts.next(), parts.next()) {
                    pairs.push((o.to_owned(), n.to_owned()));
                }
            }
            _ => {}
        }
    }
    if pairs.is_empty() {
        return Err("撤销记录损坏，无法撤销。".to_owned());
    }
    Ok((pairs, order))
}

pub fn plan_changes(pairs: &[(String, String)], order: &[String], order_before: &[String]) -> bool {
    pairs.iter().any(|(o, n)| o != n) || order != order_before
}

pub fn apply_plan_on_disk(
    model: &mut ProfileModel,
    pairs: Vec<(String, String)>,
    order: Vec<String>,
    save_undo: bool,
    undo_file: &Path,
) -> Result<String, String> {
    let order_before = model.current_order();
    if !plan_changes(&pairs, &order, &order_before) {
        return Err("没有需要修改的内容。".to_owned());
    }
    // 重名检查（忽略大小写，与 Windows 文件系统一致）。
    let mut seen: HashSet<String> = HashSet::new();
    for name in &order {
        let key = name.to_lowercase();
        if !seen.insert(key) {
            return Err(format!("计算出的新名称有重复，已中止：{name}"));
        }
    }
    let enabled_old = model.enabled_map();

    // 需要改名的真实模组目录与分隔符占位目录（存在对应文件夹时一起改名，保持原 MO2 占位格式一致）。
    let mut dir_changes: Vec<(String, String)> = Vec::new();
    let mut had_dir: HashSet<String> = HashSet::new();
    for (old, new) in &pairs {
        if old == new {
            continue;
        }
        if model.mods_dir.join(old).is_dir() {
            had_dir.insert(old.clone());
            dir_changes.push((old.clone(), new.clone()));
        }
    }
    // 两阶段重命名：先全部挪到临时名，再改成目标名，避免互换/整块换字母时互相占名。
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut staged: Vec<(String, String, PathBuf)> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    for (i, (old, new)) in dir_changes.iter().enumerate() {
        let src = model.mods_dir.join(old);
        let tmp = model.mods_dir.join(format!(
            "{TMP_PREFIX}{i:04}_{stamp}__"
        ));
        match fs::rename(&src, &tmp) {
            Ok(()) => staged.push((old.clone(), new.clone(), tmp)),
            Err(_) => skipped.push((old.clone(), new.clone())),
        }
    }
    let mut renamed_ok: HashMap<String, String> = HashMap::new();
    for (old, new, tmp) in staged {
        let src = model.mods_dir.join(&old);
        let dst = model.mods_dir.join(&new);
        if dst.exists() {
            let _ = fs::rename(&tmp, &src);
            skipped.push((old, new));
            continue;
        }
        match fs::rename(&tmp, &dst) {
            Ok(()) => {
                renamed_ok.insert(old, new);
            }
            Err(_) => {
                let _ = fs::rename(&tmp, &src);
                skipped.push((old, new));
            }
        }
    }

    // old 名称 → 最终名称（目录存在但改名被跳过的保留原名；无目录的历史分组符允许直接改列表名）。
    let mut final_of_old: HashMap<String, String> = HashMap::new();
    for (old, new) in &pairs {
        let final_name = if old == new {
            old.clone()
        } else if let Some(done) = renamed_ok.get(old) {
            done.clone()
        } else if !had_dir.contains(old) {
            new.clone()
        } else {
            old.clone()
        };
        final_of_old.insert(old.clone(), final_name);
    }
    let final_order: Vec<String> = order
        .iter()
        .map(|planned| {
            pairs
                .iter()
                .find(|(_, n)| n == planned)
                .and_then(|(o, _)| final_of_old.get(o))
                .cloned()
                .unwrap_or_else(|| planned.clone())
        })
        .collect();
    let mut enabled_final: HashMap<String, bool> = HashMap::new();
    for (old, enabled) in &enabled_old {
        let final_name = final_of_old
            .get(old)
            .cloned()
            .unwrap_or_else(|| old.clone());
        enabled_final.insert(final_name, *enabled);
    }
    // 备用兜底：只要存在映射就写入启用状态（防止原表缺失时默认启用丢失禁用标记）。
    for (old, new) in &pairs {
        if let Some(enabled) = enabled_old.get(old) {
            let final_name = final_of_old.get(old).cloned().unwrap_or_else(|| new.clone());
            enabled_final.entry(final_name).or_insert(*enabled);
        }
    }

    if save_undo {
        let _ = save_undo_file(undo_file, &pairs, &order_before);
    }
    let backup_name = model.backup();
    model.write_modlist(&final_order, &enabled_final)?;

    // 重新读取，校验写入结果。
    let reloaded = ProfileModel::load(model.mods_dir.clone(), model.profile_dir.clone())?;
    *model = reloaded;
    let changed_count = pairs
        .iter()
        .filter(|(o, n)| o != n)
        .count()
        .saturating_sub(skipped.len());
    let mut msg = format!("完成：修改 {changed_count} 个模组");
    if !skipped.is_empty() {
        msg.push_str(&format!(
            "；跳过 {} 个（文件夹被占用或目标已存在）：{}",
            skipped.len(),
            skipped
                .iter()
                .take(5)
                .map(|(o, _)| o.as_str())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    if order != order_before {
        if model.current_order() == final_order {
            msg.push_str("；列表顺序已同步");
        } else {
            msg.push_str("；列表顺序未完全同步，可点击“撤销上次操作”回退");
        }
    }
    if let Some(bak) = backup_name {
        msg.push_str(&format!("；原 modlist 备份：{bak}"));
    }
    Ok(msg)
}

pub fn undo_last_on_disk(model: &mut ProfileModel, undo_file: &Path) -> Result<String, String> {
    let (pairs, order_before) = load_undo_file(undo_file)?;
    let reversed: Vec<(String, String)> = pairs.into_iter().map(|(o, n)| (n, o)).collect();
    let msg = apply_plan_on_disk(model, reversed, order_before, false, undo_file)?;
    let _ = fs::remove_file(undo_file);
    Ok(format!("已撤销上次操作 · {msg}"))
}


// ═══════════════════════════ 单元测试（纯逻辑 + 临时目录） ═══════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample_blocks() -> Vec<Block> {
        build_blocks(&[
            "A00-前置_separator".into(),
            "A02-Foo".into(),
            "01-Legacy".into(),
            "B00-界面_separator".into(),
            "B01-Bar".into(),
        ])
    }

    #[test]
    pub fn parses_prefixes_legacy_and_separators() {
        let e = parse_entry("C05-TrueHUD");
        assert_eq!(e.cat, "C");
        assert_eq!(e.num, Some(5));
        assert_eq!(e.base, "TrueHUD");
        assert!(!e.is_sep);

        let legacy = parse_entry("【前置】01-Hello");
        assert_eq!(legacy.cat, "");
        assert_eq!(legacy.base, "Hello");

        let sep = parse_entry("A00-前置_separator");
        assert!(sep.is_sep);
        assert_eq!(sep_label(&sep), "前置");
        let sep2 = parse_entry("A00-前置");
        assert!(!sep2.is_sep);
    }

    #[test]
    pub fn compute_plan_reletters_renumbers_and_handles_separators() {
        let blocks = sample_blocks();
        let (pairs, order) = compute_plan(&blocks, true, true).unwrap();
        let map: HashMap<String, String> = pairs.into_iter().collect();
        assert_eq!(map["A00-前置_separator"], "A00-前置_separator");
        assert_eq!(map["A02-Foo"], "A01-Foo");
        assert_eq!(map["01-Legacy"], "A02-Legacy");
        // B 在跳过 I/O/D 后的第二个字母是 B
        assert_eq!(map["B00-界面_separator"], "B00-界面_separator");
        assert_eq!(map["B01-Bar"], "B01-Bar");
        assert_eq!(order.len(), 5);
        assert_eq!(order.last().unwrap(), "B01-Bar");
    }

    #[test]
    pub fn compute_plan_respects_letter_count_limit() {
        let mut blocks = Vec::new();
        for i in 0..30 {
            blocks.push(Block {
                letter: "A".into(),
                label: format!("G{i}"),
                sep: None,
                items: Vec::new(),
            });
        }
        assert!(compute_plan(&blocks, true, true).is_err());
        assert!(compute_plan(&blocks, false, true).is_ok());
    }

    #[test]
    pub fn scan_reports_unprefixed_mismatch_duplicates_and_gaps() {
        let blocks = build_blocks(&[
            "A00-组_separator".into(),
            "A02-One".into(),
            "A01-Two".into(),
            "A01-Three".into(),
            "B03-Four".into(),
            "Plain".into(),
        ]);
        let issues = scan_issues(&blocks);
        assert!(issues.iter().any(|s| s.contains("序号重复")));
        assert!(issues.iter().any(|s| s.contains("序号与列表顺序不一致")));
        assert!(issues.iter().any(|s| s.contains("序号不连续")));
        assert!(issues.iter().any(|s| s.contains("字母与类别不符")));
        assert!(issues.iter().any(|s| s.contains("无前缀")));
    }

    pub fn temp_root(tag: &str) -> PathBuf {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mossc_pm_test_{tag}_{millis}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn write_test_profile(root: &Path) -> (PathBuf, PathBuf) {
        let mods = root.join("mods");
        let profile = root.join("profiles/Test");
        fs::create_dir_all(&mods).unwrap();
        fs::create_dir_all(&profile).unwrap();
        for name in [
            "A00-前置_separator",
            "A02-Foo",
            "01-Legacy",
            "B00-界面_separator",
            "B01-Bar",
        ] {
            fs::create_dir_all(mods.join(name)).unwrap();
        }
        fs::write(mods.join("A02-Foo/foo.txt"), b"foo").unwrap();
        for sep in ["A00-前置_separator", "B00-界面_separator"] {
            fs::write(
                mods.join(sep).join("meta.ini"),
                b"[General]\r\nmodid=0\r\nversion=\r\nnewestVersion=\r\ncategory=0\r\ninstallationFile=\r\n\r\n[installedFiles]\r\nsize=0\r\n",
            )
            .unwrap();
        }
        let modlist = "# This file was automatically generated by Mod Organizer.\r\n\
-B01-Bar\r\n\
+A02-Foo\r\n\
+B00-界面_separator\r\n\
+01-Legacy\r\n\
-A00-前置_separator\r\n\
*DLC: Dawnguard\r\n";
        fs::write(profile.join("modlist.txt"), modlist).unwrap();
        (mods, profile)
    }

    #[test]
    pub fn apply_plan_renames_folders_preserves_states_order_and_undo() {
        let root = temp_root("apply");
        let (mods, profile) = write_test_profile(&root);
        let undo = root.join("undo.txt");
        let mut model = ProfileModel::load(mods.clone(), profile.clone()).unwrap();
        assert_eq!(model.current_order().first().unwrap(), "A00-前置_separator");
        assert_eq!(model.current_order().last().unwrap(), "B01-Bar");
        let blocks = build_blocks(&model.current_order());
        let (pairs, order) = compute_plan(&blocks, true, true).unwrap();
        let msg = apply_plan_on_disk(&mut model, pairs, order, true, &undo).unwrap();
        assert!(msg.contains("完成：修改"), "{msg}");
        assert!(mods.join("A01-Legacy").is_dir());
        assert!(mods.join("B01-Foo/foo.txt").is_file());
        assert!(mods.join("B02-Bar").is_dir());
        assert!(mods.join("A00-前置_separator/meta.ini").is_file());
        assert!(mods.join("B00-界面_separator/meta.ini").is_file());
        assert!(!mods.join("A02-Foo").exists());
        assert!(!mods.join("B01-Bar").exists());
        // 禁用状态保留：B02-Bar 原本是禁用的。
        let text = fs::read_to_string(profile.join("modlist.txt")).unwrap();
        assert!(text.contains("-B02-Bar"), "{text}");
        assert!(text.contains("+B01-Foo"), "{text}");
        assert!(text.contains("+A01-Legacy"), "{text}");
        assert!(text.contains("*DLC: Dawnguard"), "{text}");
        assert!(text.contains("# This file was automatically generated by Mod Organizer."));
        // 备份生成。
        let bak_count = fs::read_dir(&profile)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".bak"))
            .count();
        assert_eq!(bak_count, 1);

        // 撤销后恢复原状。
        let msg = undo_last_on_disk(&mut model, &undo).unwrap();
        assert!(msg.contains("已撤销"), "{msg}");
        assert!(mods.join("A02-Foo/foo.txt").is_file());
        assert!(mods.join("01-Legacy").is_dir());
        assert!(mods.join("B01-Bar").is_dir());
        assert!(!mods.join("B01-Foo").exists());
        assert!(!undo.exists());
        let restored = fs::read_to_string(profile.join("modlist.txt")).unwrap();
        assert!(restored.contains("*DLC: Dawnguard"));
        assert!(restored.contains("+01-Legacy"));
        assert!(restored.contains("-B01-Bar"));
    }

    #[test]
    pub fn apply_plan_skips_occupied_folder_without_breaking_list() {
        let root = temp_root("skip");
        let (mods, profile) = write_test_profile(&root);
        let undo = root.join("undo2.txt");
        let mut model = ProfileModel::load(mods.clone(), profile).unwrap();
        // 手工占用目标名，模拟无法改名。
        fs::create_dir_all(mods.join("A01-Foo")).unwrap();
        let pairs = vec![("A02-Foo".to_owned(), "A01-Foo".to_owned())];
        let order = vec!["A01-Foo".to_owned()];
        let msg = apply_plan_on_disk(&mut model, pairs, order, false, &undo).unwrap();
        assert!(msg.contains("跳过"), "{msg}");
        assert!(mods.join("A02-Foo").is_dir());
        assert!(model.current_order().contains(&"A02-Foo".to_owned()));
    }

    #[test]
    fn apply_plan_renames_separator_placeholder_folders_and_meta() {
        let root = temp_root("sep_rename");
        let (mods, profile) = write_test_profile(&root);
        let undo = root.join("undo_sep.txt");
        let mut model = ProfileModel::load(mods.clone(), profile.clone()).unwrap();
        let pairs = vec![
            (
                "A00-前置_separator".to_owned(),
                "C00-前置_separator".to_owned(),
            ),
            ("A02-Foo".to_owned(), "A01-Foo".to_owned()),
            ("01-Legacy".to_owned(), "A02-Legacy".to_owned()),
            (
                "B00-界面_separator".to_owned(),
                "B00-界面_separator".to_owned(),
            ),
            ("B01-Bar".to_owned(), "B01-Bar".to_owned()),
        ];
        let order = vec![
            "C00-前置_separator".to_owned(),
            "A01-Foo".to_owned(),
            "A02-Legacy".to_owned(),
            "B00-界面_separator".to_owned(),
            "B01-Bar".to_owned(),
        ];
        apply_plan_on_disk(&mut model, pairs, order, true, &undo).unwrap();
        assert!(mods.join("C00-前置_separator/meta.ini").is_file());
        assert!(!mods.join("A00-前置_separator").exists());
        let text = fs::read_to_string(profile.join("modlist.txt")).unwrap();
        assert!(text.contains("-C00-前置_separator"), "{text}");
        assert!(!text.contains("A00-前置_separator"), "{text}");
        let msg = undo_last_on_disk(&mut model, &undo).unwrap();
        assert!(msg.contains("已撤销"), "{msg}");
        assert!(mods.join("A00-前置_separator/meta.ini").is_file());
        assert!(!mods.join("C00-前置_separator").exists());
    }
}
