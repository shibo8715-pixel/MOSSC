//! 统一文件写事务：带“期望当前内容”校验与整批失败回滚的文件修改辅助。
//!
//! 供操作历史、批量元数据编辑等需要“先确认文件未被外部修改，再原子替换，任一失败恢复整批”
//! 的链路复用，避免各模块各自维护一套写入与回滚循环。

use super::*;

/// 一次文件修改：`before` 为期望的当前内容（`None` 表示期望文件不存在），
/// `after` 为写入后的内容（`None` 表示删除文件）。
pub(super) struct FileEdit {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

fn read_optional(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

/// 校验单个文件的当前内容与 `expected` 一致后写入 `target`；不一致返回中文错误。
pub(super) fn apply_checked(
    path: &Path,
    expected: Option<&[u8]>,
    target: Option<&[u8]>,
) -> Result<(), String> {
    let current = read_optional(path);
    if current.as_deref() != expected {
        return Err(format!(
            "文件已被其他操作或外部修改：{}",
            path.display()
        ));
    }
    match target {
        Some(bytes) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
            }
            AtomicStore::save(path, bytes)
                .map(|_| ())
                .map_err(|e| format!("写入 {} 失败：{e}", path.display()))
        }
        None => match current {
            Some(_) => std::fs::remove_file(path)
                .map_err(|e| format!("移除 {} 失败：{e}", path.display())),
            None => Ok(()),
        },
    }
}

/// 整批应用文件修改：先全部校验当前内容与 `before` 一致（避免部分写入后才发现冲突），
/// 再逐文件原子写入；任一写入失败时恢复本批已写入文件的原始内容。
pub(super) fn apply_batch(edits: &[FileEdit]) -> Result<(), String> {
    for edit in edits {
        let current = read_optional(&edit.path);
        if current != edit.before {
            return Err(format!(
                "文件已被其他操作或外部修改：{}",
                edit.path.display()
            ));
        }
    }
    let mut applied: Vec<usize> = Vec::new();
    for (idx, edit) in edits.iter().enumerate() {
        let result: Result<(), String> = match &edit.after {
            Some(bytes) => (|| {
                if let Some(parent) = edit.path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
                }
                AtomicStore::save(&edit.path, bytes)
                    .map(|_| ())
                    .map_err(|e| format!("写入 {} 失败：{e}", edit.path.display()))
            })(),
            None => match &edit.before {
                Some(_) => std::fs::remove_file(&edit.path)
                    .map_err(|e| format!("移除 {} 失败：{e}", edit.path.display())),
                None => Ok(()),
            },
        };
        if let Err(err) = result {
            for &back in applied.iter().rev() {
                let prev = &edits[back];
                match &prev.before {
                    Some(bytes) => {
                        let _ = AtomicStore::save(&prev.path, bytes);
                    }
                    None => {
                        let _ = std::fs::remove_file(&prev.path);
                    }
                }
            }
            return Err(err);
        }
        applied.push(idx);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mossc-filetx-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn batch_verifies_all_before_writing_and_rolls_back_on_failure() {
        let dir = temp_dir("batch");
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, b"old-a").unwrap();
        std::fs::write(&b, b"old-b").unwrap();
        let edits = vec![
            FileEdit {
                path: a.clone(),
                before: Some(b"old-a".to_vec()),
                after: Some(b"new-a".to_vec()),
            },
            FileEdit {
                path: b.clone(),
                before: Some(b"wrong".to_vec()),
                after: Some(b"new-b".to_vec()),
            },
        ];
        assert!(apply_batch(&edits).is_err());
        assert_eq!(std::fs::read(&a).unwrap(), b"old-a", "整批校验失败不得写入任何文件");

        // 第二个目标目录不可创建导致写入失败时，第一个已写文件应恢复原内容。
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"file").unwrap();
        let bad = blocker.join("b.txt");
        let edits = vec![
            FileEdit {
                path: a.clone(),
                before: Some(b"old-a".to_vec()),
                after: Some(b"new-a".to_vec()),
            },
            FileEdit {
                path: bad,
                before: None,
                after: Some(b"new-b".to_vec()),
            },
        ];
        assert!(apply_batch(&edits).is_err());
        assert_eq!(std::fs::read(&a).unwrap(), b"old-a", "失败后应回滚已写入文件");
        let _ = mossc_vfs::remove_tree_fast(&dir);
    }
}
