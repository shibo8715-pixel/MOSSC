//! 模组说明与预览图发现。

use super::super::*;

pub fn read_mod_readme(dir: &Path) -> (Option<String>, Option<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return (None, None);
    };
    let mut candidates: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().starts_with("readme"))
        })
        .collect();
    candidates.sort_by(|a, b| {
        let an = a.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        let bn = b.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        // 优先纯文本 readme，其次按名称排序。
        let at = an.ends_with(".txt") || an.ends_with(".md");
        let bt = bn.ends_with(".txt") || bn.ends_with(".md");
        bt.cmp(&at).then(an.cmp(&bn))
    });
    let Some(path) = candidates.into_iter().next() else {
        return (None, None);
    };
    let name = path.file_name().and_then(|n| n.to_str()).map(str::to_owned);
    let bytes = fs::read(&path).unwrap_or_default();
    let take = bytes.len().min(16 * 1024);
    let text = String::from_utf8_lossy(&bytes[..take]).into_owned();
    (name, Some(text))
}

pub fn find_preview_image(dir: &Path) -> Option<PathBuf> {
    fn is_image(p: &Path) -> bool {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp"))
    }
    fn collect(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for e in rd.filter_map(|e| e.ok()) {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_file() {
                if is_image(&p) {
                    out.push(p);
                }
            } else if ft.is_dir() && depth < 1 {
                collect(&p, depth + 1, out);
            }
        }
    }
    let mut found = Vec::new();
    collect(dir, 0, &mut found);
    found.sort_by(|a, b| {
        let rank = |p: &Path| {
            let rel = p.strip_prefix(dir).unwrap_or(p);
            let s = rel.to_string_lossy().to_ascii_lowercase();
            let depth = if s.contains('/') { 1 } else { 0 };
            let named = if s.contains("preview") { 0 } else { 1 };
            (depth, named, s)
        };
        rank(a).cmp(&rank(b))
    });
    found.into_iter().next()
}
