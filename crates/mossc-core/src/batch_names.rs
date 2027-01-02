//! 批量改名命名算法：对同目录内多选项目统一改为一个基础名，自动避让扩展名冲突与已占用名称。
//!
//! 规则与资源管理器一致：
//! - 所选项目扩展名互不相同（按不区分大小写比较；目录与无扩展名文件视为同一类）时，全部使用
//!   原扩展名且不编号；同一扩展名出现多次时，按扩展名分别从 `(1)` 起编号；
//! - 已被其他项目占用的编号自动跳过；
//! - 所选项目自身的旧名称视为可用（再次按同一规则改名保持稳定）；
//! - 目标名被占用时跳到下一个可用编号，绝不覆盖已有文件。

use std::collections::{HashMap, HashSet};

/// 一个待改名项目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchItem {
    /// 当前名称（不含目录部分）。
    pub name: String,
    /// 保留的扩展名（含点；目录或无扩展名为空串）。
    pub ext: String,
    pub is_dir: bool,
    /// 所在目录分组键（不同目录互不冲突）。
    pub folder: usize,
}

/// 按当前目录已有名称（任意大小写）计算每个项目的新名称。
pub fn compute_batch_names(
    stem: &str,
    items: &[BatchItem],
    existing_names: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut taken: HashMap<usize, HashSet<String>> = HashMap::new();
    for item in items {
        taken.entry(item.folder).or_default();
    }
    for name in existing_names {
        // 未指定目录的已有名称归入第一个分组（常见单目录场景）。
        let folder = items.first().map(|i| i.folder).unwrap_or(0);
        taken.entry(folder).or_default().insert(name.to_lowercase());
    }
    // 同一目录内按扩展名统计数量，决定是否编号。
    let mut counts: HashMap<(usize, String), usize> = HashMap::new();
    for item in items {
        *counts
            .entry((item.folder, item.ext.to_lowercase()))
            .or_default() += 1;
    }
    let mut next: HashMap<(usize, String), usize> = HashMap::new();
    // 任一目录内只要有一组扩展名重复，所有项目都按扩展名从 (1) 起编号。
    let numbered_folders: HashSet<usize> = counts
        .iter()
        .filter(|(_, count)| **count > 1)
        .map(|((folder, _), _)| *folder)
        .collect();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let set = taken.entry(item.folder).or_default();
        set.remove(&item.name.to_lowercase());
        let ext_key = (item.folder, item.ext.to_lowercase());
        let numbered = numbered_folders.contains(&item.folder);
        let name = if numbered {
            let counter = next.entry(ext_key).or_insert(1);
            loop {
                let candidate = format!("{stem} ({counter}){}", item.ext);
                *counter += 1;
                if !set.contains(&candidate.to_lowercase()) {
                    break candidate;
                }
            }
        } else {
            let plain = format!("{stem}{}", item.ext);
            if !set.contains(&plain.to_lowercase()) {
                plain
            } else {
                let ext_key = (item.folder, item.ext.to_lowercase());
                let counter = next.entry(ext_key).or_insert(1);
                loop {
                    let candidate = format!("{stem} ({counter}){}", item.ext);
                    *counter += 1;
                    if !set.contains(&candidate.to_lowercase()) {
                        break candidate;
                    }
                }
            }
        };
        set.insert(name.to_lowercase());
        out.push(name);
    }
    let _ = items.iter().map(|i| i.is_dir).count();
    out
}

/// 由文件名推导保留的扩展名（含点；目录与无扩展名/隐藏文件返回空串）。
pub fn extension_of(name: &str, is_dir: bool) -> String {
    if is_dir {
        return String::new();
    }
    match name.rfind('.') {
        Some(pos) if pos > 0 && pos + 1 < name.len() => name[pos..].to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<BatchItem> {
        names
            .iter()
            .map(|raw| {
                let is_dir = raw.ends_with('/');
                let name = raw.trim_end_matches('/').to_string();
                BatchItem {
                    ext: extension_of(&name, is_dir),
                    name,
                    is_dir,
                    folder: 0,
                }
            })
            .collect()
    }

    #[test]
    fn distinct_extensions_keep_plain_name() {
        let list = items(&["a.txt", "b.docx", "c.png"]);
        let names = compute_batch_names("x", &list, Vec::new());
        assert_eq!(names, ["x.txt", "x.docx", "x.png"]);
    }

    #[test]
    fn repeated_extensions_are_numbered_by_extension() {
        let list = items(&["a.txt", "b.docx", "c.txt", "d.png"]);
        let names = compute_batch_names("x", &list, Vec::new());
        assert_eq!(names, ["x (1).txt", "x (1).docx", "x (2).txt", "x (1).png"]);
    }

    #[test]
    fn existing_numbers_are_skipped_and_own_names_are_free() {
        let list = items(&["a.dat", "b.dat"]);
        let existing = vec!["x (1).dat".to_string(), "x (1).txt".to_string()];
        let names = compute_batch_names("x", &list, existing);
        assert_eq!(names, ["x (2).dat", "x (3).dat"]);
    }

    #[test]
    fn plain_taken_name_gets_first_free_number() {
        let list = items(&["a.jpg", "b.png", "c/"]);
        let existing = vec!["new.jpg".to_string(), "new (2).jpg".to_string()];
        let names = compute_batch_names("new", &list, existing);
        assert_eq!(names, ["new (1).jpg", "new.png", "new"]);
    }

    #[test]
    fn case_only_changes_and_other_case_are_handled_by_taken_set() {
        let list = items(&["a.TXT", "b.txt"]);
        let names = compute_batch_names("x", &list, Vec::new());
        assert_eq!(names, ["x (1).TXT", "x (2).txt"]);
        let list = items(&["old.txt"]);
        let names = compute_batch_names("New", &list, vec!["new.txt".to_string()]);
        assert_eq!(names, ["New (1).txt"]);
    }
}
