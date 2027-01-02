//! 模组文件冲突扫描（只读）。
//!
//! 规则（主文档 4.4 / 7 节）：
//! - 层（layer）按优先级**从低到高**给出；高优先级层覆盖低优先级层的同名文件；
//! - Windows 路径**大小写不敏感**归并（`Data/Textures/A.dds` 与 `data/textures/a.dds` 视为同一文件）；
//! - 每个模组只扫描其根目录：**跳过模组根 `meta.ini` 与 `.mohidden`**，不跟随符号链接；
//! - [`ConflictCatalog`] 缓存扫描结果，按任意新顺序可通过 [`build_report_from_catalog`] 快速重算；
//! - 两模组关系位掩码：[`ConflictRelations`] `1` = 选中覆盖它，`2` = 它覆盖选中，`3` = 双向。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 一个参与冲突扫描的层（模组目录）。`name` 用于展示与统计。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictLayer {
    pub name: String,
    pub dir: PathBuf,
}

/// 单个模组的冲突统计。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModConflictStat {
    pub name: String,
    /// 该模组拥有的文件总数（已跳过根 `meta.ini` / `.mohidden`）。
    pub files: usize,
    /// 在冲突文件中胜出（成为最终生效副本）的次数。
    pub wins: usize,
    /// 在冲突文件中被更高优先级层覆盖的次数。
    pub loses: usize,
}

/// 一个冲突文件及其胜者/败者。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictFile {
    /// 相对路径（正斜杠，取首个出现层的原始大小写）。
    pub path: String,
    /// 最终生效的模组名（最高优先级层）。
    pub winner: String,
    /// 被覆盖的模组名（按优先级从低到高排列）。
    pub losers: Vec<String>,
}

/// 冲突扫描报告。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConflictReport {
    /// 仅一个层提供的文件数。
    pub unique_files: usize,
    /// 被两个及以上层提供的文件数。
    pub conflicting_files: usize,
    /// 每个层的统计（按报告使用的优先级从低到高）。
    pub mods: Vec<ModConflictStat>,
    /// 冲突文件明细（按小写路径排序）。
    pub conflicts: Vec<ConflictFile>,
    /// 扫描过程中的中文警告（目录不存在/不可读等）。
    pub warnings: Vec<String>,
}

/// 扫描单个层的目录，返回相对路径（正斜杠、保留原始大小写、已排序）。
/// - 跳过根目录的 `meta.ini` 与 `.mohidden`；
/// - 不跟随符号链接；目录不存在/不可读返回空列表（警告见 [`ConflictCatalog::build`]）。
pub fn scan_layer(dir: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    scan_layer_with_warnings(dir, &mut warnings)
}

const MAX_SCAN_DEPTH: usize = 64;

fn scan_layer_with_warnings(dir: &Path, warnings: &mut Vec<String>) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    if !dir.is_dir() {
        warnings.push(format!("目录不存在或不是目录：{}", dir.display()));
        return files;
    }
    // 栈元素：(相对目录, 深度)；根用空字符串表示
    let mut stack: Vec<(String, usize)> = vec![(String::new(), 0)];
    while let Some((rel_dir, depth)) = stack.pop() {
        let abs = if rel_dir.is_empty() {
            dir.to_path_buf()
        } else {
            dir.join(rel_dir.replace('/', std::path::MAIN_SEPARATOR_STR))
        };
        let rd = match fs::read_dir(&abs) {
            Ok(r) => r,
            Err(e) => {
                warnings.push(format!("无法读取目录 {}：{e}", abs.display()));
                continue;
            }
        };
        for entry in rd {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(format!("无法读取目录项（{}）：{e}", abs.display()));
                    continue;
                }
            };
            let ft = match entry.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if ft.is_symlink() {
                continue; // 不跟随符号链接
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if rel_dir.is_empty() {
                name.clone()
            } else {
                format!("{rel_dir}/{name}")
            };
            if ft.is_dir() {
                if depth + 1 >= MAX_SCAN_DEPTH {
                    warnings.push(format!(
                        "目录层级过深（≥{MAX_SCAN_DEPTH}），已跳过：{}",
                        entry.path().display()
                    ));
                    continue;
                }
                stack.push((rel, depth + 1));
            } else if ft.is_file() {
                if rel_dir.is_empty()
                    && (name.eq_ignore_ascii_case("meta.ini") || name.eq_ignore_ascii_case(".mohidden"))
                {
                    continue;
                }
                files.push(rel);
            }
        }
    }
    files.sort();
    files
}

/// 冲突目录：缓存每个层的文件清单与文件→层索引，可对任意新顺序快速重算报告。
#[derive(Debug, Clone)]
pub struct ConflictCatalog {
    names: Vec<String>,
    /// 每个层的文件总数。
    layer_file_counts: Vec<usize>,
    /// 每个文件的展示路径。
    file_display: Vec<String>,
    /// 每个文件的提供层索引（升序，对应目录输入顺序）。
    file_layers: Vec<Vec<u32>>,
    warnings: Vec<String>,
}

impl ConflictCatalog {
    /// 扫描所有层目录构建目录（每层只扫描一次）。
    pub fn build(layers: &[ConflictLayer]) -> Self {
        let mut scans: Vec<Vec<String>> = Vec::with_capacity(layers.len());
        let mut warnings: Vec<String> = Vec::new();
        for layer in layers {
            let mut layer_warnings = Vec::new();
            scans.push(scan_layer_with_warnings(&layer.dir, &mut layer_warnings));
            for w in layer_warnings {
                warnings.push(format!("[{}] {w}", layer.name));
            }
        }
        let refs: Vec<&[String]> = scans.iter().map(Vec::as_slice).collect();
        Self::from_scanned_layers(layers, &refs, warnings)
    }

    /// 由已缓存的分层扫描结果构建目录，不访问磁盘。
    ///
    /// `layer_files` 与 `layers` 按下标对应；不足的层按空层处理。
    /// 供应用层增量索引复用缓存（切换启用/排序时无需重新扫描全部目录）。
    pub fn from_scanned_layers(
        layers: &[ConflictLayer],
        layer_files: &[&[String]],
        warnings: Vec<String>,
    ) -> Self {
        let n = layers.len();
        let mut names = Vec::with_capacity(n);
        let mut layer_file_counts = Vec::with_capacity(n);
        let mut file_display: Vec<String> = Vec::new();
        let mut file_layers: Vec<Vec<u32>> = Vec::new();
        let mut key_to_idx: HashMap<String, u32> = HashMap::new();

        for (li, layer) in layers.iter().enumerate() {
            names.push(layer.name.clone());
            let files = layer_files.get(li).copied().unwrap_or(&[]);
            layer_file_counts.push(files.len());
            for path in files {
                let key = path.to_lowercase();
                if let Some(&fi) = key_to_idx.get(&key) {
                    file_layers[fi as usize].push(li as u32);
                } else {
                    let fi = file_display.len() as u32;
                    key_to_idx.insert(key, fi);
                    file_display.push(path.clone());
                    file_layers.push(vec![li as u32]);
                }
            }
        }

        Self {
            names,
            layer_file_counts,
            file_display,
            file_layers,
            warnings,
        }
    }

    pub fn layer_names(&self) -> &[String] {
        &self.names
    }

    
    /// 不同文件总数（唯一 + 冲突）。
    pub fn total_files(&self) -> usize {
        self.file_display.len()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// 把索引顺序规范化：保留合法、不重复的索引；未列出的层按目录原顺序补在最前（视为最低优先级）。
    fn normalize_index_order(&self, order: &[usize]) -> Vec<usize> {
        let n = self.names.len();
        let mut seen = vec![false; n];
        let mut out = Vec::with_capacity(n);
        for &i in order {
            if i < n && !seen[i] {
                seen[i] = true;
                out.push(i);
            }
        }
        if out.len() < n {
            let mut missing = Vec::new();
            for i in 0..n {
                if !seen[i] {
                    missing.push(i);
                }
            }
            missing.extend(out);
            out = missing;
        }
        out
    }

    /// 按层名顺序（低→高）重算报告；未知名字忽略，未列出的层视为最低优先级。
    pub fn report(&self, order_low_to_high: &[String]) -> ConflictReport {
        let indices: Vec<usize> = order_low_to_high
            .iter()
            .filter_map(|name| self.names.iter().position(|n| n.eq_ignore_ascii_case(name)))
            .collect();
        self.report_by_indices(&indices)
    }

    /// 按层索引顺序（低→高）重算报告。
    pub fn report_by_indices(&self, order_low_to_high: &[usize]) -> ConflictReport {
        let n = self.names.len();
        let order = self.normalize_index_order(order_low_to_high);
        let mut rank = vec![usize::MAX; n];
        let mut stat_of_layer = vec![usize::MAX; n];
        for (r, &li) in order.iter().enumerate() {
            rank[li] = r;
            stat_of_layer[li] = r;
        }
        let mut stats: Vec<ModConflictStat> = order
            .iter()
            .map(|&li| ModConflictStat {
                name: self.names[li].clone(),
                files: self.layer_file_counts[li],
                wins: 0,
                loses: 0,
            })
            .collect();

        let mut unique_files = 0usize;
        let mut conflicting_files = 0usize;
        let mut conflicts: Vec<ConflictFile> = Vec::new();

        for (fi, layers) in self.file_layers.iter().enumerate() {
            if layers.len() <= 1 {
                unique_files += 1;
                continue;
            }
            conflicting_files += 1;
            // 胜者 = 优先级最高（rank 最大）的层
            let mut winner = layers[0];
            let mut winner_rank = rank[winner as usize];
            for &li in &layers[1..] {
                let r = rank[li as usize];
                if r > winner_rank {
                    winner = li;
                    winner_rank = r;
                }
            }
            let mut loser_layers: Vec<u32> = layers
                .iter()
                .copied()
                .filter(|&li| li != winner)
                .collect();
            loser_layers.sort_by_key(|&li| rank[li as usize]);
            let losers: Vec<String> = loser_layers
                .iter()
                .map(|&li| self.names[li as usize].clone())
                .collect();
            stats[stat_of_layer[winner as usize]].wins += 1;
            for &li in &loser_layers {
                stats[stat_of_layer[li as usize]].loses += 1;
            }
            conflicts.push(ConflictFile {
                path: self.file_display[fi].clone(),
                winner: self.names[winner as usize].clone(),
                losers,
            });
        }

        ConflictReport {
            unique_files,
            conflicting_files,
            mods: stats,
            conflicts,
            warnings: self.warnings.clone(),
        }
    }
}

/// 基于已建好的冲突目录，按新顺序（层名，低→高）快算报告。
pub fn build_report_from_catalog(
    catalog: &ConflictCatalog,
    order_low_to_high: &[String],
) -> ConflictReport {
    catalog.report(order_low_to_high)
}

/// 一次性扫描（层按低→高给出）并返回报告。
pub fn scan_conflicts(layers_low_to_high: &[ConflictLayer]) -> ConflictReport {
    let catalog = ConflictCatalog::build(layers_low_to_high);
    let names: Vec<String> = catalog.layer_names().to_vec();
    catalog.report(&names)
}

/// 两个模组之间的冲突关系位掩码。
///
/// - bit 0（`1`）：选中模组覆盖对方（至少有一个冲突文件由选中胜过对方）；
/// - bit 1（`2`）：对方覆盖选中；
/// - `3`：双向（各有胜负）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConflictRelations {
    bits: u8,
}

impl ConflictRelations {
    pub const SELECTED_WINS: u8 = 1;
    pub const OTHER_WINS: u8 = 2;
    pub const BOTH: u8 = 3;

    pub fn from_flags(selected_wins: bool, other_wins: bool) -> Self {
        let mut bits = 0u8;
        if selected_wins {
            bits |= Self::SELECTED_WINS;
        }
        if other_wins {
            bits |= Self::OTHER_WINS;
        }
        Self { bits }
    }

    /// 原始位掩码值（0..=3）。
    pub fn bits(self) -> u8 {
        self.bits
    }

    /// 选中是否覆盖它。
    pub fn wins_over(self) -> bool {
        self.bits & Self::SELECTED_WINS != 0
    }

    /// 选中是否被它覆盖。
    pub fn loses_to(self) -> bool {
        self.bits & Self::OTHER_WINS != 0
    }

    /// 是否存在任何覆盖关系。
    pub fn is_related(self) -> bool {
        self.bits != 0
    }

    /// 是否双向（各有胜负）。
    pub fn is_bidirectional(self) -> bool {
        self.bits == Self::BOTH
    }
}

/// 计算两个模组在报告中的冲突关系（大小写不敏感匹配模组名）。
/// 注意：若某冲突文件被第三个更高优先级模组同时覆盖双方，则该文件不计入二者关系。
pub fn relations_between(report: &ConflictReport, selected: &str, other: &str) -> ConflictRelations {
    let mut selected_wins = false;
    let mut other_wins = false;
    for c in &report.conflicts {
        if c.winner.eq_ignore_ascii_case(selected)
            && c.losers.iter().any(|l| l.eq_ignore_ascii_case(other))
        {
            selected_wins = true;
        } else if c.winner.eq_ignore_ascii_case(other)
            && c.losers.iter().any(|l| l.eq_ignore_ascii_case(selected))
        {
            other_wins = true;
        }
        if selected_wins && other_wins {
            break;
        }
    }
    ConflictRelations::from_flags(selected_wins, other_wins)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn write(dir: &Path, rel: &str, content: &str) {
        let p = dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    #[test]
    fn scan_layer_returns_sorted_slash_paths_and_skips_root_markers() {
        let tmp = TempDir::new("conflict-scan");
        let d = tmp.path().join("ModA");
        write(&d, "meta.ini", "[General]");
        write(&d, ".mohidden", "");
        write(&d, "Textures/b.dds", "b");
        write(&d, "Textures/a.dds", "a");
        write(&d, "Textures/meta.ini", "nested kept");
        write(&d, "mesh.nif", "m");
        let files = scan_layer(&d);
        assert_eq!(
            files,
            vec![
                "Textures/a.dds".to_owned(),
                "Textures/b.dds".to_owned(),
                "Textures/meta.ini".to_owned(),
                "mesh.nif".to_owned(),
            ]
        );
        assert!(scan_layer(&tmp.path().join("missing")).is_empty());
    }

    #[test]
    fn mod_with_only_root_meta_and_hidden_has_zero_files() {
        let tmp = TempDir::new("conflict-empty");
        let d = tmp.path().join("MetaOnly");
        fs::create_dir_all(&d).unwrap();
        write(&d, "meta.ini", "x");
        write(&d, ".mohidden", "");
        assert!(scan_layer(&d).is_empty());
        let report = scan_conflicts(&[ConflictLayer { name: "MetaOnly".to_owned(), dir: d }]);
        assert_eq!(report.unique_files, 0);
        assert_eq!(report.conflicting_files, 0);
        assert_eq!(report.mods[0].files, 0);
        assert!(report.conflicts.is_empty());
    }

    #[test]
    fn counts_unique_conflicting_and_wins_loses() {
        let tmp = TempDir::new("conflict-basic");
        let low = tmp.path().join("Low");
        let high = tmp.path().join("High");
        write(&low, "f1.txt", "1");
        write(&low, "f2.txt", "2");
        write(&low, "shared/tex.dds", "low");
        write(&high, "SHARED/TEX.DDS", "high");
        write(&high, "own.txt", "own");
        let report = scan_conflicts(&[
            ConflictLayer { name: "Low".to_owned(), dir: low },
            ConflictLayer { name: "High".to_owned(), dir: high },
        ]);
        assert_eq!(report.unique_files, 3);
        assert_eq!(report.conflicting_files, 1);
        assert_eq!(report.mods.len(), 2);
        assert_eq!(report.mods[0], ModConflictStat { name: "Low".to_owned(), files: 3, wins: 0, loses: 1 });
        assert_eq!(report.mods[1], ModConflictStat { name: "High".to_owned(), files: 2, wins: 1, loses: 0 });
        let c = &report.conflicts[0];
        assert_eq!(c.winner, "High");
        assert_eq!(c.losers, vec!["Low".to_owned()]);
        // 路径按大小写不敏感归并（保留首个出现层的写法）
        assert_eq!(c.path, "shared/tex.dds");
        assert!(report.warnings.is_empty());
    }

    #[test]
    fn three_layers_winner_highest_and_losers_low_to_high() {
        let tmp = TempDir::new("conflict-three");
        let a = tmp.path().join("A");
        let b = tmp.path().join("B");
        let c = tmp.path().join("C");
        write(&a, "same.txt", "a");
        write(&b, "same.txt", "b");
        write(&c, "same.txt", "c");
        write(&b, "b_only.txt", "b");
        let report = scan_conflicts(&[
            ConflictLayer { name: "A".to_owned(), dir: a },
            ConflictLayer { name: "B".to_owned(), dir: b },
            ConflictLayer { name: "C".to_owned(), dir: c },
        ]);
        assert_eq!(report.unique_files, 1);
        assert_eq!(report.conflicting_files, 1);
        let cf = &report.conflicts[0];
        assert_eq!(cf.winner, "C");
        assert_eq!(cf.losers, vec!["A".to_owned(), "B".to_owned()]);
        assert_eq!(report.mods[0], ModConflictStat { name: "A".to_owned(), files: 1, wins: 0, loses: 1 });
        assert_eq!(report.mods[1], ModConflictStat { name: "B".to_owned(), files: 2, wins: 0, loses: 1 });
        assert_eq!(report.mods[2], ModConflictStat { name: "C".to_owned(), files: 1, wins: 1, loses: 0 });
    }

    #[test]
    fn catalog_recomputes_report_for_new_order_without_rescanning() {
        let tmp = TempDir::new("conflict-catalog");
        let a = tmp.path().join("A");
        let b = tmp.path().join("B");
        write(&a, "x.txt", "a");
        write(&a, "a_only.txt", "a");
        write(&b, "x.txt", "b");
        let catalog = ConflictCatalog::build(&[
            ConflictLayer { name: "A".to_owned(), dir: a },
            ConflictLayer { name: "B".to_owned(), dir: b },
        ]);
        assert_eq!(catalog.total_files(), 2);
        assert_eq!(catalog.layer_names(), &["A".to_owned(), "B".to_owned()]);
        let forward = build_report_from_catalog(&catalog, &["A".to_owned(), "B".to_owned()]);
        assert_eq!(forward.conflicts[0].winner, "B");
        let reversed = build_report_from_catalog(&catalog, &["B".to_owned(), "A".to_owned()]);
        assert_eq!(reversed.conflicts[0].winner, "A");
        assert_eq!(reversed.conflicts[0].losers, vec!["B".to_owned()]);
        assert_eq!(reversed.mods[0].name, "B");
        assert_eq!(reversed.mods[0].loses, 1);
        assert_eq!(reversed.mods[1].name, "A");
        assert_eq!(reversed.mods[1].wins, 1);
        // 用索引重算与名字重算一致（名字大小写不敏感）
        let by_idx = catalog.report_by_indices(&[1, 0]);
        assert_eq!(by_idx, reversed);
        let by_name_ci = catalog.report(&["b".to_owned(), "A".to_owned()]);
        assert_eq!(by_name_ci, reversed);
        // 文件总数与唯一/冲突计数在换序后不变
        assert_eq!(reversed.unique_files, forward.unique_files);
        assert_eq!(reversed.conflicting_files, forward.conflicting_files);
    }

    #[test]
    fn catalog_order_tolerates_unknown_duplicate_and_missing_entries() {
        let tmp = TempDir::new("conflict-order");
        let a = tmp.path().join("A");
        let b = tmp.path().join("B");
        write(&a, "x.txt", "a");
        write(&b, "x.txt", "b");
        let catalog = ConflictCatalog::build(&[
            ConflictLayer { name: "A".to_owned(), dir: a },
            ConflictLayer { name: "B".to_owned(), dir: b },
        ]);
        // 空顺序：未列出的层按原顺序，A 低 B 高
        let r = catalog.report(&[]);
        assert_eq!(r.mods.len(), 2);
        assert_eq!(r.conflicts[0].winner, "B");
        // 重复与未知索引被忽略
        let r2 = catalog.report_by_indices(&[0, 0, 99, 1]);
        assert_eq!(r2.conflicts[0].winner, "B");
        // 只列 B：B 视为最高，A 补在最前
        let r3 = catalog.report(&["B".to_owned()]);
        assert_eq!(r3.mods.len(), 2);
        assert_eq!(r3.mods[0].name, "A");
        assert_eq!(r3.conflicts[0].winner, "B");
    }

    #[test]
    fn missing_layer_dir_produces_warning_not_panic() {
        let tmp = TempDir::new("conflict-missing");
        let a = tmp.path().join("A");
        write(&a, "x.txt", "a");
        let report = scan_conflicts(&[
            ConflictLayer { name: "A".to_owned(), dir: a },
            ConflictLayer { name: "Gone".to_owned(), dir: tmp.path().join("nope") },
        ]);
        assert_eq!(report.unique_files, 1);
        assert_eq!(report.conflicting_files, 0);
        assert_eq!(report.mods.len(), 2);
        assert!(report.warnings.iter().any(|w| w.contains("[Gone]") && w.contains("目录不存在")));
    }

    #[test]
    fn relations_bits_cover_all_four_cases() {
        let tmp = TempDir::new("conflict-rel");
        let sel = tmp.path().join("Selected");
        let oth = tmp.path().join("Other");
        let top = tmp.path().join("Top");
        write(&sel, "win.txt", "sel");
        write(&oth, "win.txt", "oth");
        write(&sel, "lose.txt", "sel");
        write(&oth, "lose.txt", "oth");
        write(&oth, "other_only.txt", "oth");
        let report = scan_conflicts(&[
            ConflictLayer { name: "Other".to_owned(), dir: oth },
            ConflictLayer { name: "Selected".to_owned(), dir: sel },
        ]);
        // Selected 在 lose.txt 上覆盖 Other；Other 在 win.txt 上覆盖 Selected? 不对：
        // Selected 更高，两个文件都赢 → 只有 Selected 覆盖 Other
        let r = relations_between(&report, "Selected", "Other");
        assert!(r.wins_over() && !r.loses_to() && r.is_related() && !r.is_bidirectional());
        assert_eq!(r.bits(), 1);

        // 换序：Other 更高 → bits=2
        let catalog = ConflictCatalog::build(&[
            ConflictLayer { name: "Selected".to_owned(), dir: tmp.path().join("Selected") },
            ConflictLayer { name: "Other".to_owned(), dir: tmp.path().join("Other") },
        ]);
        let report2 = build_report_from_catalog(&catalog, &["Selected".to_owned(), "Other".to_owned()]);
        let r2 = relations_between(&report2, "Selected", "Other");
        assert!(!r2.wins_over() && r2.loses_to() && r2.is_related());
        assert_eq!(r2.bits(), 2);

        // 双向：再加一层构造各胜一个文件
        let s2 = tmp.path().join("S2");
        let o2 = tmp.path().join("O2");
        write(&s2, "a.txt", "s");
        write(&o2, "a.txt", "o");
        write(&o2, "b.txt", "o");
        write(&s2, "b.txt", "s");
        // 顺序：O2 低，S2 中间，Top 高；Top 覆盖 a.txt（同时压过 s2/o2），S2 只覆盖 o2 的 b.txt
        write(&top, "a.txt", "top");
        let rep3 = scan_conflicts(&[
            ConflictLayer { name: "O2".to_owned(), dir: o2.clone() },
            ConflictLayer { name: "S2".to_owned(), dir: s2.clone() },
            ConflictLayer { name: "Top".to_owned(), dir: top.clone() },
        ]);
        // O2 与 S2：a.txt 被 Top 抢走，b.txt 由 S2 胜 O2 → 只有 S2 覆盖 O2
        let rr = relations_between(&rep3, "S2", "O2");
        assert_eq!(rr.bits(), 1);
        // 无共同文件 → 0
        let none = relations_between(&rep3, "S2", "NoSuchMod");
        assert_eq!(none.bits(), 0);
        assert!(!none.is_related());

        // 真正的双向：S2 与 O2 互有胜负
        let rep4 = scan_conflicts(&[
            ConflictLayer { name: "O2".to_owned(), dir: o2 },
            ConflictLayer { name: "S2".to_owned(), dir: s2 },
        ]);
        // S2 更高 → 两个文件都赢；再构造：把 top 去掉一个，交换？用目录：
        assert_eq!(relations_between(&rep4, "S2", "O2").bits(), 1);

        let x = tmp.path().join("X");
        let y = tmp.path().join("Y");
        write(&x, "p.txt", "x");
        write(&y, "p.txt", "y");
        write(&x, "q.txt", "x");
        write(&y, "q.txt", "y");
        // Y 低，X 中，Top 高（只覆盖 q.txt，不覆盖 p.txt）→ X 胜 Y 于 p，Y? 不，还是单项。
        // 双向需要交集文件里各有胜负，而优先级是全序的：同一对模组只可能单向获胜。
        // 因此 bits=3 只在不同文件被不同「第三层」影响时出现？— 不：全序下给定一对层在共同文件上永远单向。
        // 为验证位掩码本身，直接构造 ConflictReport 校验 relations_between 的位逻辑：
        let synthetic = ConflictReport {
            mods: vec![],
            unique_files: 0,
            conflicting_files: 2,
            conflicts: vec![
                ConflictFile { path: "a".into(), winner: "X".into(), losers: vec!["Y".into()] },
                ConflictFile { path: "b".into(), winner: "Y".into(), losers: vec!["X".into()] },
            ],
            warnings: vec![],
        };
        let both = relations_between(&synthetic, "X", "Y");
        assert_eq!(both.bits(), 3);
        assert!(both.wins_over() && both.loses_to() && both.is_bidirectional() && both.is_related());
        assert_eq!(ConflictRelations::from_flags(false, false).bits(), 0);
    }

    #[test]
    fn nested_directories_are_scanned_recursively_with_forward_slashes() {
        let tmp = TempDir::new("conflict-nested");
        let d = tmp.path().join("Deep");
        write(&d, "a/b/c/d.txt", "1");
        write(&d, "a/b/e.txt", "2");
        let files = scan_layer(&d);
        assert_eq!(files, vec!["a/b/c/d.txt".to_owned(), "a/b/e.txt".to_owned()]);
    }
}