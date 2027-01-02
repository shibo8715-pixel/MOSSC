//! 外部 Agent 受控数据文件 API：只允许在数据根或软件安装根内操作，禁止绝对路径、`..` 与越界符号链接。

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::agent::json_string;
use crate::download::JsonValue;
use mossc_core::atomic::AtomicStore;

const MAX_FS_READ_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FS_WRITE_BYTES: usize = 2 * 1024 * 1024;

impl super::AppService {
    pub(super) fn handle_agent_fs(&mut self, req: &JsonValue) -> Result<String, String> {
        let action = req
            .get("action")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 action".to_owned())?;
        let root_kind = req.get("root").and_then(|v| v.as_str()).unwrap_or("data");
        let base = match root_kind {
            "data" => self.root.clone(),
            "app" | "manager" => self.app_root.clone(),
            other => return Err(format!("不支持的 root：{other}（可用 data / app）")),
        };
        let result = match action {
            "list" => self.agent_fs_list(&base, req)?,
            "read" => self.agent_fs_read(&base, req)?,
            "write" => self.agent_fs_write(&base, req)?,
            "mkdir" => self.agent_fs_mkdir(&base, req)?,
            "delete" => self.agent_fs_delete(&base, req)?,
            "move" => self.agent_fs_move_copy(&base, req, true)?,
            "copy" => self.agent_fs_move_copy(&base, req, false)?,
            "stat" => self.agent_fs_stat(&base, req)?,
            other => return Err(format!("不支持的 fs action：{other}")),
        };
        Ok(result)
    }

    fn agent_fs_list(&self, base: &Path, req: &JsonValue) -> Result<String, String> {
        let rel = req.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let dir = agent_safe_join(base, rel, true)?;
        let rd = fs::read_dir(&dir).map_err(|e| format!("读取目录失败：{e}"))?;
        let mut items: Vec<(String, bool, u64)> = Vec::new();
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let meta = entry.metadata().ok();
            items.push((
                name,
                meta.as_ref().is_some_and(|m| m.is_dir()),
                meta.as_ref().map(|m| m.len()).unwrap_or(0),
            ));
        }
        items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        let entries = items
            .iter()
            .map(|(name, is_dir, size)| {
                format!(
                    "{{\"name\":{},\"is_dir\":{is_dir},\"size\":{size}}}",
                    json_string(name)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        Ok(format!(
            "{{\"ok\":true,\"action\":\"list\",\"path\":{},\"entries\":[{entries}]}}",
            json_string(&agent_relative_display(base, &dir))
        ))
    }

    fn agent_fs_read(&self, base: &Path, req: &JsonValue) -> Result<String, String> {
        let rel = req
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 path".to_owned())?;
        let path = agent_safe_join(base, rel, false)?;
        let meta = fs::metadata(&path).map_err(|e| format!("读取文件信息失败：{e}"))?;
        if !meta.is_file() {
            return Err("目标不是文件".to_owned());
        }
        if meta.len() > MAX_FS_READ_BYTES {
            return Err(format!(
                "文件大小 {} 字节超过单次读取上限 {} 字节",
                meta.len(),
                MAX_FS_READ_BYTES
            ));
        }
        let bytes = fs::read(&path).map_err(|e| format!("读取文件失败：{e}"))?;
        let text = String::from_utf8(bytes).map_err(|_| "目标文件不是 UTF-8 文本".to_owned())?;
        Ok(format!(
            "{{\"ok\":true,\"action\":\"read\",\"path\":{},\"size\":{},\"content\":{}}}",
            json_string(rel),
            meta.len(),
            json_string(&text)
        ))
    }

    fn agent_fs_write(&mut self, base: &Path, req: &JsonValue) -> Result<String, String> {
        let rel = req
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 path".to_owned())?;
        let content = req
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 content".to_owned())?;
        if content.len() > MAX_FS_WRITE_BYTES {
            return Err(format!("写入内容超过上限 {} 字节", MAX_FS_WRITE_BYTES));
        }
        let append = matches!(req.get("append"), Some(JsonValue::Bool(true)));
        let base = agent_ensure_base(base)?;
        let path = agent_safe_join(&base, rel, false)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建父目录失败：{e}"))?;
        }
        let bytes = if append {
            let mut buf = fs::read(&path).unwrap_or_default();
            buf.extend_from_slice(content.as_bytes());
            if buf.len() > MAX_FS_WRITE_BYTES {
                return Err(format!("追加后内容超过上限 {} 字节", MAX_FS_WRITE_BYTES));
            }
            buf
        } else {
            content.as_bytes().to_vec()
        };
        AtomicStore::save(&path, &bytes).map_err(|e| format!("写入文件失败：{e}"))?;
        self.push_recent_message(format!(
            "Agent 文件操作：write {}（{} 字节）",
            agent_relative_display(&base, &path),
            bytes.len()
        ));
        self.agent.revision = self.agent.revision.wrapping_add(1);
        Ok(format!(
            "{{\"ok\":true,\"action\":\"write\",\"path\":{},\"bytes\":{}}}",
            json_string(rel),
            bytes.len()
        ))
    }

    fn agent_fs_mkdir(&mut self, base: &Path, req: &JsonValue) -> Result<String, String> {
        let rel = req
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 path".to_owned())?;
        let base = agent_ensure_base(base)?;
        let path = agent_safe_join(&base, rel, false)?;
        fs::create_dir_all(&path).map_err(|e| format!("创建目录失败：{e}"))?;
        self.push_recent_message(format!(
            "Agent 文件操作：mkdir {}",
            agent_relative_display(&base, &path)
        ));
        self.agent.revision = self.agent.revision.wrapping_add(1);
        Ok(format!(
            "{{\"ok\":true,\"action\":\"mkdir\",\"path\":{}}}",
            json_string(rel)
        ))
    }

    fn agent_fs_delete(&mut self, base: &Path, req: &JsonValue) -> Result<String, String> {
        let rel = req
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 path".to_owned())?;
        let path = agent_safe_join(base, rel, false)?;
        let canon_base = fs::canonicalize(base).map_err(|e| format!("读取根目录失败：{e}"))?;
        if path == base || path == canon_base {
            return Err("不能删除根目录".to_owned());
        }
        let meta = fs::metadata(&path).map_err(|e| format!("读取目标信息失败：{e}"))?;
        if meta.is_dir() {
            mossc_vfs::remove_tree_fast(&path).map_err(|e| format!("删除目录失败：{e}"))?;
        } else {
            fs::remove_file(&path).map_err(|e| format!("删除文件失败：{e}"))?;
        }
        self.push_recent_message(format!("Agent 文件操作：delete {}", rel));
        self.agent.revision = self.agent.revision.wrapping_add(1);
        Ok(format!(
            "{{\"ok\":true,\"action\":\"delete\",\"path\":{}}}",
            json_string(rel)
        ))
    }

    fn agent_fs_move_copy(
        &mut self,
        base: &Path,
        req: &JsonValue,
        is_move: bool,
    ) -> Result<String, String> {
        let from_rel = req
            .get("from")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 from".to_owned())?;
        let to_rel = req
            .get("to")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 to".to_owned())?;
        let base = agent_ensure_base(base)?;
        let from = agent_safe_join(&base, from_rel, false)?;
        let to = agent_safe_join(&base, to_rel, false)?;
        if !from.exists() {
            return Err("源路径不存在".to_owned());
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目标父目录失败：{e}"))?;
        }
        if to.exists() {
            return Err("目标路径已存在".to_owned());
        }
        if is_move {
            if fs::rename(&from, &to).is_err() {
                agent_copy_path(&from, &to)?;
                agent_remove_path(&from)?;
            }
        } else {
            agent_copy_path(&from, &to)?;
        }
        let action = if is_move { "move" } else { "copy" };
        self.push_recent_message(format!("Agent 文件操作：{action} {from_rel} -> {to_rel}"));
        self.agent.revision = self.agent.revision.wrapping_add(1);
        Ok(format!(
            "{{\"ok\":true,\"action\":\"{action}\",\"from\":{},\"to\":{}}}",
            json_string(from_rel),
            json_string(to_rel)
        ))
    }

    fn agent_fs_stat(&self, base: &Path, req: &JsonValue) -> Result<String, String> {
        let rel = req
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "缺少字符串字段 path".to_owned())?;
        let path = agent_safe_join(base, rel, true)?;
        let meta = fs::metadata(&path).map_err(|e| format!("读取目标信息失败：{e}"))?;
        Ok(format!(
            "{{\"ok\":true,\"action\":\"stat\",\"path\":{},\"is_dir\":{},\"size\":{}}}",
            json_string(rel),
            meta.is_dir(),
            meta.len()
        ))
    }
}

fn agent_ensure_base(base: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(base).map_err(|e| format!("创建根目录失败：{e}"))?;
    fs::canonicalize(base).map_err(|e| format!("读取根目录失败：{e}"))
}

fn agent_safe_join(base: &Path, rel: &str, allow_dir: bool) -> Result<PathBuf, String> {
    let rel = rel.trim();
    if rel.is_empty() || rel == "." {
        if allow_dir {
            return fs::canonicalize(base).map_err(|e| format!("读取根目录失败：{e}"));
        }
        return Err("路径不能为空".to_owned());
    }
    if rel.contains('\0') {
        return Err("路径包含非法字符".to_owned());
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return Err("不允许绝对路径".to_owned());
    }
    for comp in p.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err("路径不允许包含 ..、盘符或根目录".to_owned()),
        }
    }
    fs::create_dir_all(base).map_err(|e| format!("创建根目录失败：{e}"))?;
    let canon_base = fs::canonicalize(base).map_err(|e| format!("读取根目录失败：{e}"))?;
    let target = canon_base.join(p);
    // 已存在路径直接规范化校验；不存在路径校验其最近的已存在祖先，防止通过符号链接越界。
    let mut existing = target.as_path();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            return Err("无法解析目标路径".to_owned());
        };
        if parent == existing {
            return Err("无法解析目标路径".to_owned());
        }
        existing = parent;
    }
    let canon_existing = fs::canonicalize(existing).map_err(|e| format!("解析路径失败：{e}"))?;
    if !canon_existing.starts_with(&canon_base) {
        return Err("路径越出允许的根目录".to_owned());
    }
    if target.exists() {
        let canon_target = fs::canonicalize(&target).map_err(|e| format!("解析路径失败：{e}"))?;
        if !canon_target.starts_with(&canon_base) {
            return Err("路径越出允许的根目录".to_owned());
        }
        Ok(canon_target)
    } else {
        Ok(target)
    }
}

fn agent_relative_display(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .display()
        .to_string()
        .replace('\\', "/")
}

fn agent_remove_path(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        mossc_vfs::remove_tree_fast(path).map_err(|e| format!("删除目录失败：{e}"))
    } else {
        fs::remove_file(path).map_err(|e| format!("删除文件失败：{e}"))
    }
}

fn agent_copy_path(from: &Path, to: &Path) -> Result<(), String> {
    if from.is_dir() {
        fs::create_dir_all(to).map_err(|e| format!("创建目录失败：{e}"))?;
        for entry in fs::read_dir(from).map_err(|e| format!("读取目录失败：{e}"))?.flatten() {
            agent_copy_path(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ()).map_err(|e| format!("复制文件失败：{e}"))
    }
}
