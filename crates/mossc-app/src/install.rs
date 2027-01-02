//! 封装包安装：ZIP/7z 原生解压、RAR 走系统 bsdtar、FOMOD 解析与安全落盘。
//!
//! 所有路径穿越检查复用 `mossc_core::archive` / `fomod`；解包工作目录直接创建在
//! 安装包所在目录内的隐藏文件夹（用于预览/FOMOD/冲突选择），确认后把文件移动
//! 到 `<mods_dir>/<new_mod>/` 等最终目录并立即清理，不使用数据根暂存或系统临时目录。

use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use mossc_core::archive::{
    is_module_config_path, parse_module_config, parse_zip_central_directory, parse_zip_eocd,
    select_default, selection_from_matrix, summarize_zip_entries, validate_archive_entry_path,
    FomodSelection, ZipSummary,
};
use mossc_core::fomod::{validate_install_path, InstallFile, ModuleConfig};
use mossc_core::meta::MetaIni;

use crate::model::InstallMode;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);

/// 安装来源：封装包（有临时解压目录，可延迟解压）或用户文件夹（只读复制，不移动源文件）。
#[derive(Debug, Clone)]
pub(crate) enum InstallSource {
    Archive {
        archive_name: String,
        archive_path: PathBuf,
        staging_dir: PathBuf,
        /// true = 预览阶段只取了 FOMOD 配置/摘要，确认安装时再完整解压到 staging。
        extraction_pending: bool,
        /// 归档内条目总数（用于解压进度展示）。
        entry_count: usize,
    },
    Folder {
        folder_name: String,
    },
}

impl InstallSource {
    pub(crate) fn archive_name(&self) -> &str {
        match self {
            InstallSource::Archive { archive_name, .. } => archive_name,
            InstallSource::Folder { folder_name } => folder_name,
        }
    }

    pub(crate) fn is_folder(&self) -> bool {
        matches!(self, InstallSource::Folder { .. })
    }

    pub(crate) fn staging_dir(&self) -> Option<&Path> {
        match self {
            InstallSource::Archive { staging_dir, .. } => Some(staging_dir),
            InstallSource::Folder { .. } => None,
        }
    }

    pub(crate) fn extraction_pending(&self) -> bool {
        matches!(
            self,
            InstallSource::Archive {
                extraction_pending: true,
                ..
            }
        )
    }
}

/// 已在后台解析完成的安装预览（保留 staging 供确认安装）。
#[derive(Debug, Clone)]
pub(crate) struct PreparedInstall {
    /// 目标模组基础名（未去重；冲突时由安装方式决定替换/覆盖/新增）。
    pub install_name: String,
    /// 模组列表/模组目录中已存在的同名模组（原大小写）；无冲突为 None。
    pub conflict_with: Option<String>,
    /// 从下载记录/已安装模组 meta 带入的来源元数据（N 网 ID / 来源 URL / 版本）。
    pub source_meta: crate::model::DownloadMeta,
    /// 安装来源（封装包或文件夹）。
    pub source: InstallSource,
    /// 内容根：普通包为 staging/文件夹根；FOMOD 为 `fomod/` 所在模组的根目录。
    pub root_dir: PathBuf,
    pub fomod: Option<ModuleConfig>,
    pub selection: Option<FomodSelection>,
    pub selected_files: Vec<InstallFile>,
    /// FOMOD 解析时使用的“当前虚拟 Data 中已存在的文件”集合（小写路径）；切换选项重算条件时复用，
    /// 保证 `fileDependency`（游戏本体/已启用模组文件、主模组 ESP 等）在预览与切换后判定一致。
    pub fomod_existing_files: std::collections::BTreeSet<String>,
    pub preview: InstallPreviewLite,
}

/// 安装预览（序列化到 `AppEvent::InstallPreview` 的中间数据）。
#[derive(Debug, Clone)]
pub(crate) struct InstallPreviewLite {
    pub module_name: String,
    pub is_fomod: bool,
    pub file_count: usize,
    pub summary: String,
    pub steps: Vec<PreviewStep>,
}

#[derive(Debug, Clone)]
pub(crate) struct PreviewStep {
    pub name: String,
    pub groups: Vec<PreviewGroup>,
}

#[derive(Debug, Clone)]
pub(crate) struct PreviewGroup {
    pub name: String,
    pub rule: String,
    pub options: Vec<PreviewOption>,
}

#[derive(Debug, Clone)]
pub(crate) struct PreviewOption {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub selected: bool,
    pub file_count: usize,
}

/// 安装结果（后台线程返回给服务层）。
#[derive(Debug, Clone)]
pub(crate) struct InstalledMod {
    pub install_name: String,
    pub dest_dir: PathBuf,
    pub file_count: usize,
    pub is_fomod: bool,
    /// 实际使用的写入方式。
    pub mode: InstallMode,
    /// 写入前目标目录是否已存在（回滚判断用）。
    pub existed_before: bool,
}

/// 安装查重所需的已安装模组身份：目录名与 N 网模组 ID。
#[derive(Debug, Clone)]
pub(crate) struct ExistingMod {
    pub name: String,
    pub nexus_id: Option<String>,
}

/// 查找已安装模组的冲突目标：
/// - 优先按目标目录同名（忽略大小写）匹配已有模组，手动安装或来源元数据不可靠时
///   也能稳定进入 替换 / 覆盖 / 新增 选择流程；
/// - 目标目录不同名时再按 N 网模组 ID 确认身份（同一 ID 唯一匹配即返回；同一模组
///   页面安装出多个模组且目标目录不同名时不猜测）。
fn conflict_for(base: &str, source_mod_id: Option<&str>, existing: &[ExistingMod]) -> Option<String> {
    let target = base.trim();
    if !target.is_empty() {
        if let Some(same_name) = existing
            .iter()
            .find(|m| m.name.trim().eq_ignore_ascii_case(target))
        {
            return Some(same_name.name.clone());
        }
    }
    let source_id = source_mod_id.map(str::trim).filter(|s| !s.is_empty())?;
    let mut matches = existing
        .iter()
        .filter(|m| m.nexus_id.as_deref() == Some(source_id));
    let first = matches.next()?;
    if matches.next().is_none() {
        Some(first.name.clone())
    } else {
        None
    }
}

pub(crate) fn sanitize_mod_name(stem: &str) -> String {
    let mut s: String = stem
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim().trim_matches('.').to_owned();
    if s.is_empty() {
        s = "InstalledMod".to_owned();
    }
    s
}

/// 在指定工作根目录（统一为数据根 `downloads/`）内创建隐藏临时目录，
/// 用于解压后的预览/选择；调用方在安装完成或取消后负责清理。
pub(crate) fn make_work_dir_in(base: &Path, tag: &str) -> Result<PathBuf, String> {
    let safe: String = tag
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    fs::create_dir_all(base).map_err(|e| {
        format!("无法创建下载目录（{}）：{e}", base.display())
    })?;
    let n = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base.join(format!(
        ".mossc-{safe}-{}-{}-{n}",
        std::process::id(),
        now_millis()
    ));
    if dir.exists() {
        mossc_vfs::remove_tree_fast(&dir).map_err(|e| format!("清理旧工作目录失败：{e}"))?;
    }
    fs::create_dir_all(&dir).map_err(|e| {
        format!(
            "无法在下载目录创建解压临时目录（{}）：{e}",
            base.display()
        )
    })?;
    Ok(dir)
}

fn new_staging(work_base: &Path, stem: &str) -> Result<PathBuf, String> {
    make_work_dir_in(work_base, &format!("install-{stem}"))
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// 支持的封装包类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    SevenZ,
    Rar,
}

impl ArchiveKind {
    pub fn label(self) -> &'static str {
        match self {
            ArchiveKind::Zip => "ZIP",
            ArchiveKind::SevenZ => "7Z",
            ArchiveKind::Rar => "RAR",
        }
    }
}

/// 按文件名扩展名识别受支持的压缩包（.zip / .7z / .rar，忽略大小写）。
pub fn archive_kind_from_name(name: &str) -> Option<ArchiveKind> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.ends_with(".zip") {
        Some(ArchiveKind::Zip)
    } else if lower.ends_with(".7z") {
        Some(ArchiveKind::SevenZ)
    } else if lower.ends_with(".rar") {
        Some(ArchiveKind::Rar)
    } else {
        None
    }
}

/// 文件名是否为受支持的压缩包（安装筛选、下载页可安装判断共用）。
pub fn is_supported_archive_name(name: &str) -> bool {
    archive_kind_from_name(name).is_some()
}

/// 路径是否属于 `fomod/` 或 `__MACOSX/`（不计入“将安装的内容文件”）。
fn is_non_install_path(path: &str) -> bool {
    path.replace('\\', "/")
        .split('/')
        .any(|s| s.eq_ignore_ascii_case("fomod") || s.eq_ignore_ascii_case("__MACOSX"))
}

fn is_macosx_path(path: &str) -> bool {
    path.replace('\\', "/")
        .split('/')
        .any(|s| s.eq_ignore_ascii_case("__MACOSX"))
}

/// 读取 ZIP 中央目录，返回摘要、可安装文件数、FOMOD 配置条目路径。
pub(crate) fn inspect_zip_archive_file(path: &Path) -> Result<(ZipSummary, usize, Option<String>), String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len < 22 {
        return Err("不是有效的 ZIP 文件（长度不足）".to_owned());
    }
    let tail_len = len.min(22 + 65535 + 64) as usize;
    file.seek(SeekFrom::End(-(tail_len as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0u8; tail_len];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let (entries_total, cd_offset, cd_size) = parse_zip_eocd(&tail)?;
    let end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "ZIP 中央目录越界".to_owned())?;
    if end > len || cd_size > 256 * 1024 * 1024 || entries_total > 100_000 {
        return Err("ZIP 中央目录异常".to_owned());
    }
    file.seek(SeekFrom::Start(cd_offset))
        .map_err(|e| e.to_string())?;
    let mut cd = vec![0u8; cd_size as usize];
    file.read_exact(&mut cd).map_err(|e| e.to_string())?;
    let entries = parse_zip_central_directory(&cd, entries_total)?;
    let summary = summarize_zip_entries(&entries);
    let installable = entries
        .iter()
        .filter(|e| !e.is_dir && !is_non_install_path(&e.name))
        .count();
    let fomod_entry = entries
        .iter()
        .find(|e| !e.is_dir && !is_macosx_path(&e.name) && is_module_config_path(&e.name))
        .map(|e| e.name.clone());
    Ok((summary, installable, fomod_entry))
}

fn is_sevenz_archive(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| archive_kind_from_name(name) == Some(ArchiveKind::SevenZ))
}

fn is_zip_archive(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| archive_kind_from_name(name) == Some(ArchiveKind::Zip))
}

/// 详细列表结果：(条目总数, 文件数, 可安装文件数, 是否含 FOMOD, FOMOD 配置条目路径)。
fn inspect_external_archive_detailed(
    path: &Path,
) -> Result<(usize, usize, usize, bool, Option<String>), String> {
    if is_sevenz_archive(path) {
        let entries = crate::sevenz::list_entries(path)?;
        let mut total = 0usize;
        let mut files = 0usize;
        let mut installable = 0usize;
        let mut has_fomod = false;
        let mut fomod_entry: Option<String> = None;
        for entry in entries {
            total += 1;
            if entry.is_dir {
                continue;
            }
            files += 1;
            if !is_non_install_path(&entry.name) {
                installable += 1;
            }
            if !is_macosx_path(&entry.name) && is_module_config_path(&entry.name) {
                has_fomod = true;
                if fomod_entry.is_none() {
                    fomod_entry = Some(entry.name);
                }
            }
        }
        return Ok((total, files, installable, has_fomod, fomod_entry));
    }
    let mut cmd = Command::new("tar");
    cmd.arg("-tf").arg(path);
    crate::platform::hide_console(&mut cmd);
    let output = cmd
        .output()
        .map_err(|e| format!("无法调用系统解压工具（tar.exe）：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "压缩包无法解析（tar 退出码 {:?}）：{}",
            output.status.code(),
            err.trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut total = 0usize;
    let mut files = 0usize;
    let mut installable = 0usize;
    let mut has_fomod = false;
    let mut fomod_entry: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        validate_archive_entry_path(line)?;
        total += 1;
        let is_dir = line.ends_with('/') || line.ends_with('\\');
        if !is_dir {
            files += 1;
            if !is_non_install_path(line) {
                installable += 1;
            }
        }
        if !is_dir && !is_macosx_path(line) && is_module_config_path(line) {
            has_fomod = true;
            if fomod_entry.is_none() {
                fomod_entry = Some(line.to_owned());
            }
        }
    }
    Ok((total, files, installable, has_fomod, fomod_entry))
}

/// 使用系统内置 bsdtar（`tar.exe`）解压封装包（ZIP / 7z / RAR）到 staging，
/// 并通过 `tar -v` 输出到 stderr 的逐条解压记录回调进度（bsdtar 的 verbose 走 stderr）。
/// `patterns` 非空时只解压匹配的归档成员（FOMOD 仅写出最终选中的目录/文件，避免解出大量未选项）。
fn extract_archive_with_progress(
    archive: &Path,
    staging: &Path,
    total_entries: usize,
    patterns: &[String],
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    if is_sevenz_archive(archive) {
        return crate::sevenz::extract_with_progress(archive, staging, patterns, on_progress);
    }
    if is_zip_archive(archive) {
        return crate::zip_extract::extract_with_progress(archive, staging, patterns, on_progress);
    }
    let archive_str = archive.to_string_lossy().to_string();
    let staging_str = staging.to_string_lossy().to_string();
    let mut cmd = Command::new("tar");
    cmd.arg("-xvm")
        .arg("-f")
        .arg(&archive_str)
        .arg("-C")
        .arg(&staging_str);
    if !patterns.is_empty() {
        cmd.arg("--");
        for pattern in patterns {
            cmd.arg(pattern);
        }
    }
    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    crate::platform::hide_console(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法调用系统解压工具（tar.exe）：{e}"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "无法读取系统解压工具输出".to_owned())?;
    let total = total_entries.max(1);
    let mut done = 0usize;
    let mut errors: Vec<String> = Vec::new();
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let text = String::from_utf8_lossy(&buf);
        let line = text.trim_end_matches(['\r', '\n']);
        if line.starts_with("x ") {
            done += 1;
            on_progress(done.min(total), total);
        } else if !line.trim().is_empty() && errors.len() < 20 {
            errors.push(line.to_owned());
        }
    }
    let status = child
        .wait()
        .map_err(|e| format!("等待系统解压工具结束失败：{e}"))?;
    if !status.success() {
        return Err(format!(
            "解压失败（tar 退出码 {:?}）：{}",
            status.code(),
            errors.join(" ").trim()
        ));
    }
    Ok(())
}

/// 使用系统内置 bsdtar（`tar.exe`）全量解压封装包（ZIP / 7z / RAR）到 staging。
pub(crate) fn extract_zip(archive: &Path, staging: &Path) -> Result<(), String> {
    extract_archive_with_progress(archive, staging, 0, &[], &mut |_, _| {})
}

/// 预览阶段只从压缩包取出 FOMOD 配置这一个条目，避免为弹窗先解压上万个文件。
fn extract_archive_entry(archive: &Path, staging: &Path, entry: &str) -> Result<(), String> {
    if is_sevenz_archive(archive) {
        return crate::sevenz::extract_entry(archive, staging, entry);
    }
    if is_zip_archive(archive) {
        return crate::zip_extract::extract_entry(archive, staging, entry);
    }
    let archive_str = archive.to_string_lossy().to_string();
    let staging_str = staging.to_string_lossy().to_string();
    let mut cmd = Command::new("tar");
    cmd.arg("--fast-read")
        .arg("-xf")
        .arg(&archive_str)
        .arg("-C")
        .arg(&staging_str)
        .arg(entry);
    crate::platform::hide_console(&mut cmd);
    let output = cmd
        .output()
        .map_err(|e| format!("无法调用系统解压工具（tar.exe）：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "读取 FOMOD 配置失败（tar 退出码 {:?}）：{}",
            output.status.code(),
            err.trim()
        ));
    }
    Ok(())
}

fn find_module_config(root: &Path) -> Option<(PathBuf, PathBuf)> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, PathBuf)>) {
        if depth > 4 || out.len() >= 4 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                if entry.file_name().to_string_lossy().eq_ignore_ascii_case("fomod") {
                    if let Ok(cfg_rd) = fs::read_dir(&path) {
                        for c in cfg_rd.flatten() {
                            if c.file_type().map(|t| t.is_file()).unwrap_or(false)
                                && c.file_name().to_string_lossy().eq_ignore_ascii_case("moduleconfig.xml")
                            {
                                out.push((c.path(), path.parent().unwrap_or(dir).to_path_buf()));
                                return;
                            }
                        }
                    }
                }
                walk(&path, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out.into_iter().next()
}

fn walk_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let rd = fs::read_dir(dir).map_err(|e| format!("读取临时目录失败：{e}"))?;
        for entry in rd.flatten() {
            let path = entry.path();
            let ft = entry.file_type().map_err(|e| format!("读取条目类型失败：{e}"))?;
            if ft.is_dir() {
                walk(&path, out)?;
            } else if ft.is_file() {
                out.push(path);
            }
        }
        Ok(())
    }
    walk(root, &mut out)?;
    out.sort();
    Ok(out)
}

fn rel_components(path: &Path, base: &Path) -> Result<String, String> {
    let rel = path
        .strip_prefix(base)
        .map_err(|_| format!("路径越界：{}", path.display()))?;
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return Err(format!("封装包内含非法路径段：{}", rel.display())),
        }
    }
    Ok(parts.join("/"))
}

fn copy_file_checked(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}：{e}", parent.display()))?;
    }
    fs::copy(src, dst).map_err(|e| format!("复制文件失败 {} → {}：{e}", src.display(), dst.display()))?;
    Ok(())
}

/// 归档临时目录内的文件可以直接移动到模组目标目录（通常与 staging 同盘，移动几乎瞬时）；
/// 目标已存在时先移除；跨卷或移动失败再回退普通复制。
fn move_file_checked(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {}：{e}", parent.display()))?;
    }
    if dst.exists() {
        fs::remove_file(dst)
            .map_err(|e| format!("覆盖目标文件失败 {}：{e}", dst.display()))?;
    }
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(rename_err) => fs::copy(src, dst)
            .map_err(|e| {
                format!(
                    "写入文件失败 {} → {}：{e}（移动失败：{rename_err}）",
                    src.display(),
                    dst.display()
                )
            })
            .map(|_| ()),
    }
}


/// 一条待复制文件：源文件 + 相对目标模组根的路径。
struct CopyOp {
    src: PathBuf,
    dest_rel: String,
}

/// 规范化 FOMOD `destination`：把 `.`、`./` 与多余斜杠折算为“目标模组根目录”。
fn normalize_fomod_destination(raw: &str) -> String {
    let mut s = raw.trim().replace('\\', "/");
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_owned();
    }
    s = s.trim_matches('/').to_owned();
    if s == "." {
        s.clear();
    }
    s
}

fn collect_selected_fomod(
    root: &Path,
    files: &[InstallFile],
) -> Result<Vec<CopyOp>, String> {
    let mut ops = Vec::new();
    for f in files {
        f.validate().map_err(|e| format!("FOMOD 安装路径无效：{e}"))?;
        let src = root.join(f.source.replace('\\', "/"));
        if !src.exists() {
            return Err(format!("FOMOD 选中的源文件不存在：{}", f.source));
        }
        let dest_prefix = normalize_fomod_destination(&f.destination);
        if f.is_folder {
            if !src.is_dir() {
                return Err(format!("FOMOD 需要目录但归档中是文件：{}", f.source));
            }
            for file in walk_files(&src)? {
                let sub = rel_components(&file, &src)?;
                let rel = if dest_prefix.is_empty() {
                    sub
                } else if sub.is_empty() {
                    dest_prefix.clone()
                } else {
                    format!("{}/{}", dest_prefix.trim_end_matches('/'), sub)
                };
                validate_install_path(&rel, false)
                    .map_err(|e| format!("归档内路径无法安装：{e}"))?;
                ops.push(CopyOp { src: file, dest_rel: rel });
            }
        } else {
            if !src.is_file() {
                return Err(format!("FOMOD 需要文件但归档中是目录：{}", f.source));
            }
            let name = src
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("FOMOD 源文件缺少文件名：{}", f.source))?;
            let rel = if dest_prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{}/{}", dest_prefix.trim_end_matches('/'), name)
            };
            validate_install_path(&rel, false)
                .map_err(|e| format!("归档内路径无法安装：{e}"))?;
            ops.push(CopyOp { src, dest_rel: rel });
        }
    }
    Ok(ops)
}

/// 游戏 Data 中常见的顶层内容目录；命中这些目录名时不视为封装包的多余包装层。
fn is_known_game_content_dir(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "data"
            | "textures"
            | "meshes"
            | "scripts"
            | "skse"
            | "interface"
            | "sound"
            | "music"
            | "video"
            | "seq"
            | "strings"
            | "materials"
            | "shaders"
            | "lodsettings"
            | "grass"
            | "sky"
            | "dist"
            | "source"
            | "tools"
            | "dialogueviews"
            | "netscriptframework"
            | "mcm"
            | "menus"
            | "programs"
            | "reflect"
            | "planar_reflections"
            | "precipitation"
            | "terrain"
            | "trees"
            | "lod"
            | "lodgroups"
            | "platform"
            | "facegen"
            | "facegendata"
            | "actors"
            | "animations"
            | "animation"
    )
}

fn looks_like_game_content_file(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "esp" | "esm" | "esl" | "bsa" | "ba2" | "dll"
    )
}

fn collect_plain_archive(root: &Path) -> Result<Vec<CopyOp>, String> {
    let files = walk_files(root)?;
    let mut entries: Vec<(PathBuf, Vec<String>)> = Vec::new();
    for f in files {
        let rel = rel_components(&f, root)?;
        let segs: Vec<String> = rel
            .split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if segs.is_empty() {
            continue;
        }
        if segs.iter().any(|s| s.eq_ignore_ascii_case("__MACOSX")) {
            continue;
        }
        if segs.first().is_some_and(|s| s.eq_ignore_ascii_case("fomod")) {
            continue;
        }
        if segs.len() == 1 && segs[0].eq_ignore_ascii_case("meta.ini") {
            continue;
        }
        entries.push((f, segs));
    }
    // 智能内容根识别：常见 N 网封装包会多包一层 `ModName-123-1-0/`（其中再放 Data/ 或
    // textures/meshes/插件等实际内容）。仅当所有条目共享同一个非内容目录顶层文件夹且其内部
    // 存在游戏内容特征时剥离该包装层；`SKSE/`、`textures/` 等本身就是内容根的保持原样。
    if let Some(wrapper) = entries
        .first()
        .and_then(|(_, segs)| segs.first())
        .cloned()
    {
        let single_root = !entries.is_empty()
            && entries.iter().all(|(_, segs)| {
                segs.len() >= 2
                    && segs[0].eq_ignore_ascii_case(&wrapper)
            });
        if single_root && !is_known_game_content_dir(&wrapper) {
            let inner_has_content = entries.iter().any(|(_, segs)| {
                let rest = &segs[1..];
                rest.first()
                    .is_some_and(|s| is_known_game_content_dir(s))
                    || rest
                        .last()
                        .is_some_and(|f| looks_like_game_content_file(f))
            });
            if inner_has_content {
                for (_, segs) in &mut entries {
                    segs.remove(0);
                }
            }
        }
    }
    let mut ops = Vec::new();
    for (src, mut segs) in entries {
        if segs.is_empty() {
            continue;
        }
        // 常见封装包把 Data 作为顶层包装目录：安装到模组根时剥离一层 Data。
        if segs.len() > 1 && segs[0].eq_ignore_ascii_case("data") {
            segs.remove(0);
        }
        let rel_out = segs.join("/");
        if rel_out.is_empty() {
            continue;
        }
        validate_install_path(&rel_out, false)
            .map_err(|e| format!("归档内路径无法安装：{e}"))?;
        ops.push(CopyOp {
            src,
            dest_rel: rel_out,
        });
    }
    Ok(ops)
}

/// 解析 FOMOD 配置并生成默认选择、预览步骤。
/// `existing_files` 为当前游戏本体 Data + 已启用模组 + Overwrite 中的可见文件（小写、兼容 `Data/` 前缀），
/// 用于 `fileDependency` 与 `dependencyType/patterns` 判定（自动识别游戏版本、主模组补丁等）。
fn build_fomod_preview(
    cfg_path: &Path,
    summary: String,
    file_count: usize,
    existing_files: &std::collections::BTreeSet<String>,
) -> Result<(ModuleConfig, FomodSelection, Vec<InstallFile>, InstallPreviewLite), String> {
    let xml_bytes = fs::read(cfg_path).map_err(|e| format!("读取 FOMOD 配置失败：{e}"))?;
    let xml = String::from_utf8_lossy(&xml_bytes);
    let cfg = parse_module_config(&xml).map_err(|e| format!("FOMOD 配置解析失败：{e}"))?;
    cfg.validate().map_err(|e| format!("FOMOD 配置校验失败：{e}"))?;
    if !mossc_core::archive::module_dependencies_hold(&cfg, existing_files) {
        return Err(
            "FOMOD 模块依赖不满足（moduleDependencies）：当前虚拟 Data 中缺少要求的文件或条件"
                .into(),
        );
    }
    let selection = select_default(&cfg, existing_files);
    let mut steps = Vec::new();
    for (si, step) in cfg.install_steps.iter().enumerate() {
        let mut groups = Vec::new();
        for (gi, group) in step.groups.iter().enumerate() {
            let mut options = Vec::new();
            for (pi, plugin) in group.plugins.iter().enumerate() {
                let selected = selection
                    .selected
                    .get(si)
                    .and_then(|s| s.get(gi))
                    .and_then(|g| g.get(pi))
                    .copied()
                    .unwrap_or(false);
                let resolved = mossc_core::archive::resolve_plugin_type(
                    &plugin.type_descriptor,
                    &selection.flags,
                    existing_files,
                );
                options.push(PreviewOption {
                    name: plugin.name.clone(),
                    description: plugin.description.clone(),
                    kind: format_kind(resolved),
                    selected,
                    file_count: plugin.files.len(),
                });
            }
            groups.push(PreviewGroup {
                name: group.name.clone(),
                rule: format_rule(group.group_type),
                options,
            });
        }
        steps.push(PreviewStep {
            name: step.name.clone(),
            groups,
        });
    }
    let preview = InstallPreviewLite {
        module_name: cfg.module_name.clone(),
        is_fomod: true,
        file_count,
        summary,
        steps,
    };
    Ok((cfg, selection.clone(), selection.files, preview))
}

/// 普通（无 FOMOD）预览数据。
fn plain_preview(module_name: &str, summary: String, file_count: usize) -> InstallPreviewLite {
    InstallPreviewLite {
        module_name: module_name.to_owned(),
        is_fomod: false,
        file_count,
        summary,
        steps: Vec::new(),
    }
}

/// 后台线程执行：解压 + 解析 FOMOD / 生成预览（不写模组目标目录）。
///
/// 解压工作目录统一位于数据根 `downloads/` 内的隐藏临时文件夹；来源信息由
/// 调用方从本次运行期下载记录传入，安装时直接写入目标模组自身 `meta.ini`。
pub(crate) fn prepare_archive(
    archive: &Path,
    existing: &[ExistingMod],
    fomod_existing_files: &std::collections::BTreeSet<String>,
    source_meta: crate::model::DownloadMeta,
    work_base: &Path,
) -> Result<PreparedInstall, String> {
    let archive_name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("封装包文件名无效")?
        .to_owned();
    let kind = archive_kind_from_name(&archive_name).ok_or_else(|| {
        format!("仅支持 .zip / .7z / .rar 封装包：{archive_name}")
    })?;
    let label = kind.label();
    let (archive_file_count, uncompressed_size, installable_file_count, has_fomod, fomod_entry):
        (usize, Option<u64>, usize, bool, Option<String>) = match kind {
        ArchiveKind::Zip => {
            let (s, installable, entry) = inspect_zip_archive_file(archive)?;
            (
                s.file_count,
                Some(s.uncompressed_bytes),
                installable,
                s.has_fomod,
                entry,
            )
        }
        ArchiveKind::SevenZ | ArchiveKind::Rar => {
            let (total, files, installable, has_fomod, entry) =
                inspect_external_archive_detailed(archive)?;
            if total == 0 {
                return Err("封装包为空".to_owned());
            }
            (files, None, installable, has_fomod, entry)
        }
    };
    if archive_file_count == 0 {
        return Err("封装包为空".to_owned());
    }
    let size_text = uncompressed_size
        .map(|n| format!("解压后 {}", crate::service::format_size(n)))
        .unwrap_or_else(|| match kind {
            ArchiveKind::SevenZ => "原生解压".to_owned(),
            _ => "由系统 bsdtar 解压".to_owned(),
        });

    let stem = archive
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_mod_name)
        .unwrap_or_else(|| "InstalledMod".to_owned());
    let install_name = stem.clone();
    let source_mod_id = source_meta.nexus_mod_id();
    let conflict_with = conflict_for(&install_name, source_mod_id.as_deref(), existing);
    let staging = new_staging(work_base, &stem)?;
    // 预览阶段不再完整解压：
    // - 含 FOMOD 的包只取出 ModuleConfig.xml（zip 瞬间完成；7z 仅解到该条目），立即弹出向导；
    // - 普通包直接按中央目录/列表统计生成预览；
    // 实际文件解压推迟到用户确认安装后的后台安装线程（带“解压封装包”进度）。
    let mut fully_extracted = false;
    if has_fomod {
        if let Some(entry) = fomod_entry.as_deref() {
            if let Err(e) = extract_archive_entry(archive, &staging, entry) {
                let _ = mossc_vfs::remove_tree_fast(&staging);
                return Err(e);
            }
        } else {
            // 罕见的非标准 FOMOD 路径：退回完整解压再查找。
            if let Err(e) = extract_zip(archive, &staging) {
                let _ = mossc_vfs::remove_tree_fast(&staging);
                return Err(e);
            }
            fully_extracted = true;
        }
    }

    let fomod_found = find_module_config(&staging);
    let result = if let Some((cfg_path, root_dir)) = &fomod_found {
        let file_count = installable_file_count;
        let summary_text = format!(
            "{label} · {} 个文件 · {} · FOMOD 已识别，按默认选择安装",
            archive_file_count, size_text
        );
        build_fomod_preview(cfg_path, summary_text, file_count, fomod_existing_files)
            .map(|(cfg, sel, files, preview)| {
                (Some(cfg), Some(sel), files, preview, root_dir.clone())
            })
    } else {
        let file_count = installable_file_count;
        let preview = plain_preview(
            &stem,
            format!(
                "{label} · {} 个文件 · {} · 普通封装包（直接安装可见内容）",
                archive_file_count, size_text
            ),
            file_count,
        );
        Ok((None, None, Vec::new(), preview, staging.clone()))
    };
    match result {
        Ok((fomod, selection, selected_files, preview, root_dir)) => {
            let fomod_existing = if fomod.is_some() {
                fomod_existing_files.clone()
            } else {
                std::collections::BTreeSet::new()
            };
            Ok(PreparedInstall {
                install_name,
                conflict_with,
                source_meta,
                source: InstallSource::Archive {
                    archive_name,
                    archive_path: archive.to_path_buf(),
                    staging_dir: staging,
                    extraction_pending: !fully_extracted,
                    entry_count: archive_file_count,
                },
                root_dir,
                fomod,
                selection,
                selected_files,
                fomod_existing_files: fomod_existing,
                preview,
            })
        }
        Err(e) => {
            let _ = mossc_vfs::remove_tree_fast(&staging);
            Err(e)
        }
    }
}

/// 自定义安装：以后台线程解析用户所选 Mod 文件夹（只读，不写模组目录）。
///
/// 文件夹本身就是 mod 根（可直接包含 Data/ 包装目录、FOMOD 的 fomod/ 与普通文件）。
pub(crate) fn prepare_folder(
    folder: &Path,
    existing: &[ExistingMod],
    fomod_existing_files: &std::collections::BTreeSet<String>,
) -> Result<PreparedInstall, String> {
    if !folder.is_dir() {
        return Err(format!("所选路径不是文件夹：{}", folder.display()));
    }
    let raw_name = folder
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("请选择具体的 Mod 文件夹（不能是磁盘根目录）")?
        .to_owned();
    let install_name = sanitize_mod_name(&raw_name);
    // 文件夹来源没有 N 网 ID 可确认身份，仅按目标目录同名避免直接覆盖已有模组目录。
    let conflict_with = existing
        .iter()
        .find(|m| m.name.trim().eq_ignore_ascii_case(install_name.trim()))
        .map(|m| m.name.clone());
    let fomod_found = find_module_config(folder);
    let result = if let Some((cfg_path, root_dir)) = &fomod_found {
        let file_count = count_archive_files(folder, root_dir);
        let summary = format!(
            "文件夹 · {} 个文件 · FOMOD 已识别，按默认选择安装",
            file_count
        );
        build_fomod_preview(cfg_path, summary, file_count, fomod_existing_files)
            .map(|(cfg, sel, files, preview)| {
                (Some(cfg), Some(sel), files, preview, root_dir.clone())
            })
    } else {
        let file_count = count_archive_files(folder, folder);
        let preview = plain_preview(
            &install_name,
            format!("文件夹 · {} 个文件 · 普通文件夹（直接安装可见内容）", file_count),
            file_count,
        );
        Ok((None, None, Vec::new(), preview, folder.to_path_buf()))
    };
    let (fomod, selection, selected_files, preview, root_dir) = result?;
    let fomod_existing = if fomod.is_some() {
        fomod_existing_files.clone()
    } else {
        std::collections::BTreeSet::new()
    };
    Ok(PreparedInstall {
        install_name,
        conflict_with,
        source_meta: crate::model::DownloadMeta::default(),
        source: InstallSource::Folder {
            folder_name: raw_name,
        },
        root_dir,
        fomod,
        selection,
        selected_files,
        fomod_existing_files: fomod_existing,
        preview,
    })
}

/// 切换 FOMOD 某组某选项并重算选中文件/条件 flags（单组内按规则自动互斥）。
pub(crate) fn toggle_fomod_option(
    prepared: &mut PreparedInstall,
    step: usize,
    group: usize,
    plugin: usize,
) -> Result<(), String> {
    let cfg = prepared
        .fomod
        .as_ref()
        .ok_or("当前封装包不是 FOMOD，无法切换选项")?;
    let mut matrix = prepared
        .selection
        .as_ref()
        .map(|s| s.selected.clone())
        .unwrap_or_default();
    let g = cfg
        .install_steps
        .get(step)
        .and_then(|s| s.groups.get(group))
        .ok_or("FOMOD 选项组不存在")?;
    if plugin >= g.plugins.len() {
        return Err("FOMOD 选项不存在".to_owned());
    }
    while matrix.len() <= step {
        matrix.push(Vec::new());
    }
    let step_mat = &mut matrix[step];
    while step_mat.len() <= group {
        step_mat.push(Vec::new());
    }
    let pick = &mut step_mat[group];
    pick.resize(g.plugins.len(), false);
    match g.group_type {
        mossc_core::fomod::GroupType::SelectAll => {}
        mossc_core::fomod::GroupType::SelectExactlyOne
        | mossc_core::fomod::GroupType::SelectAtMostOne => {
            let already = pick[plugin];
            for p in pick.iter_mut() {
                *p = false;
            }
            pick[plugin] = !already;
        }
        mossc_core::fomod::GroupType::SelectAtLeastOne => {
            let was = pick[plugin];
            pick[plugin] = !was;
            if !pick.iter().any(|&b| b) {
                pick[plugin] = true;
            }
        }
        mossc_core::fomod::GroupType::SelectAny => {
            pick[plugin] = !pick[plugin];
        }
    }
    let sel = selection_from_matrix(cfg, &prepared.fomod_existing_files, &matrix);
    for (si, step_preview) in prepared.preview.steps.iter_mut().enumerate() {
        for (gi, group_preview) in step_preview.groups.iter_mut().enumerate() {
            for (pi, opt) in group_preview.options.iter_mut().enumerate() {
                opt.selected = sel
                    .selected
                    .get(si)
                    .and_then(|s| s.get(gi))
                    .and_then(|g| g.get(pi))
                    .copied()
                    .unwrap_or(false);
            }
        }
    }
    prepared.selected_files = sel.files.clone();
    prepared.selection = Some(sel);
    Ok(())
}

fn format_kind(k: mossc_core::fomod::PluginType) -> String {
    match k {
        mossc_core::fomod::PluginType::Required => "必装".to_owned(),
        mossc_core::fomod::PluginType::Optional => "可选".to_owned(),
        mossc_core::fomod::PluginType::Recommended => "推荐".to_owned(),
        mossc_core::fomod::PluginType::NotUsable => "不可用".to_owned(),
        mossc_core::fomod::PluginType::CouldBeUsable => "可用".to_owned(),
    }
}

fn format_rule(r: mossc_core::fomod::GroupType) -> String {
    match r {
        mossc_core::fomod::GroupType::SelectExactlyOne => "单选".to_owned(),
        mossc_core::fomod::GroupType::SelectAtMostOne => "至多一项".to_owned(),
        mossc_core::fomod::GroupType::SelectAtLeastOne => "至少一项".to_owned(),
        mossc_core::fomod::GroupType::SelectAll => "全部安装".to_owned(),
        mossc_core::fomod::GroupType::SelectAny => "任意".to_owned(),
    }
}

fn count_archive_files(root: &Path, base: &Path) -> usize {
    walk_files(base)
        .map(|files| {
            files
                .into_iter()
                .filter(|f| {
                    rel_components(f, root)
                        .map(|rel| {
                            !rel
                                .split('/')
                                .any(|s| s.eq_ignore_ascii_case("fomod") || s.eq_ignore_ascii_case("__MACOSX"))
                        })
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0)
}

/// 在已有名称列表 + 模组目录中找不冲突的新名称（新增安装用）。
fn unique_install_name(base: &str, existing_names: &[String], mods_dir: &Path) -> String {
    let taken = |candidate: &str| {
        existing_names
            .iter()
            .any(|n| n.eq_ignore_ascii_case(candidate))
            || mods_dir.join(candidate).exists()
    };
    if !taken(base) {
        return base.to_owned();
    }
    for i in 2..=999 {
        let candidate = format!("{base}-{i}");
        if !taken(&candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", std::process::id())
}

/// 把已解析内容写入 `dest`（目录不存在则创建；已存在则同名覆盖、其余保留）。
/// `on_progress(stage, done, total)` 在准备文件清单和每写入完一个文件后回调。
fn install_into_dest(
    prepared: &PreparedInstall,
    dest: &Path,
    preserved_meta: Option<&MetaIni>,
    on_progress: &mut dyn FnMut(&str, usize, usize),
) -> Result<(usize, bool), String> {
    fs::create_dir_all(dest).map_err(|e| format!("创建模组目录失败：{e}"))?;
    let (ops, is_fomod) = if let Some(cfg) = &prepared.fomod {
        (
            collect_selected_fomod(&prepared.root_dir, &prepared.selected_files)?,
            !cfg.module_name.trim().is_empty(),
        )
    } else {
        (collect_plain_archive(&prepared.root_dir)?, false)
    };
    let total = ops.len();
    if total == 0 {
        return Err("封装包未包含可安装文件".to_owned());
    }
    // 归档封装包的文件来源是安装临时目录，落盘时直接移动，避免“解压一次 + 再复制一次”的双重 I/O；
    // 自定义文件夹安装的源目录属于用户，必须复制，不能移动。
    let disposable_source = !prepared.source.is_folder();
    let mut source_uses: std::collections::HashMap<&Path, usize> = std::collections::HashMap::new();
    if disposable_source {
        for op in &ops {
            *source_uses.entry(op.src.as_path()).or_insert(0) += 1;
        }
    }
    on_progress("写入模组文件", 0, total);
    for (i, op) in ops.iter().enumerate() {
        let target = dest.join(&op.dest_rel);
        let move_now = if disposable_source {
            let remaining = source_uses
                .get_mut(op.src.as_path())
                .expect("归档来源文件计数缺失");
            *remaining -= 1;
            *remaining == 0
        } else {
            false
        };
        if move_now {
            move_file_checked(&op.src, &target)?;
        } else {
            copy_file_checked(&op.src, &target)?;
        }
        on_progress("写入模组文件", i + 1, total);
    }
    // 写入/更新 meta.ini：替换安装保留原 meta.ini 完整文档（备注、版本、N 网来源、
    // 自定义字段等），只更新压缩包信息与本次新来源明确提供的版本/N 网来源。
    let meta_path = dest.join("meta.ini");
    let mut meta = match preserved_meta {
        Some(old) => old.clone(),
        None => match fs::read(&meta_path) {
            Ok(bytes) => MetaIni::parse(&bytes).unwrap_or_else(|_| MetaIni::empty()),
            Err(_) => MetaIni::empty(),
        },
    };
    let _ = meta.set_installation_file(prepared.source.archive_name());
    let source_id = prepared.source_meta.nexus_mod_id();
    if let Some(id) = source_id.as_deref() {
        let _ = meta.set_modid(Some(id));
    }
    let url = prepared
        .source_meta
        .source_url()
        .or_else(|| source_id.as_ref().map(|id| format!("https://www.nexusmods.com/skyrimspecialedition/mods/{id}")));
    if let Some(url) = url.as_deref() {
        let _ = meta.set_url(Some(url));
    }
    if let Some(ver) = prepared
        .source_meta
        .version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let _ = meta.set_import_version(Some(ver));
    }
    fs::write(&meta_path, meta.to_bytes()).map_err(|e| format!("写入 meta.ini 失败：{e}"))?;
    Ok((total, is_fomod))
}

/// 生成 FOMOD 选择性解压的归档成员模式列表（源路径相对内容根；根目录在归档内有包装层时补前缀）。
/// 返回空列表表示退回全量解压（无选中文件、模式过多或命令行过长）。
fn fomod_extract_patterns(prepared: &PreparedInstall, staging: &Path) -> Vec<String> {
    if prepared.fomod.is_none() || prepared.selected_files.is_empty() {
        return Vec::new();
    }
    let prefix = prepared
        .root_dir
        .strip_prefix(staging)
        .ok()
        .map(|rel| {
            rel.components()
                .filter_map(|c| match c {
                    Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default();
    let mut patterns: Vec<String> = Vec::new();
    for f in &prepared.selected_files {
        let source = f.source.replace('\\', "/");
        let source = source.trim_matches('/');
        if source.is_empty() || source == "." {
            continue;
        }
        // 含通配符的路径交给 bsdtar 可能误匹配其他成员，退回全量解压由后续步骤精确筛选。
        if source.contains(['*', '?', '[']) {
            return Vec::new();
        }
        let full = if prefix.is_empty() {
            source.to_owned()
        } else {
            format!("{prefix}/{source}")
        };
        if !patterns.contains(&full) {
            patterns.push(full);
        }
    }
    let total_len: usize = patterns.iter().map(|p| p.len() + 3).sum();
    if patterns.is_empty() || patterns.len() > 128 || total_len > 6000 {
        Vec::new()
    } else {
        patterns
    }
}

/// 后台线程执行：按安装方式写入模组目录并写 `meta.ini`，同时回报文件级进度。
pub(crate) fn install_prepared_with_progress(
    mods_dir: &Path,
    prepared: &PreparedInstall,
    mode: InstallMode,
    existing_names: &[String],
    // 新增模式下的自定义模组名（已由调用方 trim/校验；None 时用预览默认名）。
    custom_new_name: Option<&str>,
    on_progress: &mut dyn FnMut(&str, usize, usize),
) -> Result<InstalledMod, String> {
    if matches!(mode, InstallMode::Replace | InstallMode::Merge) && prepared.conflict_with.is_none()
    {
        return Err("模组列表中不存在同名模组，无法替换或覆盖".to_owned());
    }
    // 延迟解压：预览阶段只读取了目录摘要 / FOMOD 配置，这里才把封装包解到 staging。
    if let InstallSource::Archive {
        archive_path,
        staging_dir,
        extraction_pending: true,
        entry_count,
        ..
    } = &prepared.source
    {
        let progress = &mut *on_progress;
        // FOMOD 只解压最终选中的目录/文件；普通封装包仍全量解压。
        let patterns = fomod_extract_patterns(prepared, staging_dir);
        extract_archive_with_progress(
            archive_path,
            staging_dir,
            *entry_count,
            &patterns,
            &mut |done, total| progress("解压封装包", done, total),
        )
        .map_err(|e| format!("解压封装包失败：{e}"))?;
    }
    fs::create_dir_all(mods_dir).map_err(|e| format!("创建模组根目录失败：{e}"))?;
    let final_name = match mode {
        InstallMode::New => {
            let base = custom_new_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(prepared.install_name.as_str());
            unique_install_name(base, existing_names, mods_dir)
        }
        InstallMode::Replace | InstallMode::Merge => prepared
            .conflict_with
            .clone()
            .unwrap_or_else(|| prepared.install_name.clone()),
    };
    let dest = mods_dir.join(&final_name);
    let existed_before = dest.exists();
    let result: Result<(usize, bool), String> = match mode {
        InstallMode::Replace => {
            // 替换 = 完整替代原模组文件：沿用原 meta.ini 完整文档（备注、版本、N 网来源
            // 与自定义字段等），仅更新压缩包信息与本次新来源明确提供的版本/N 网信息。
            // 优先级由原目录名/modlist 位置保持不变。
            let old_meta = fs::read(dest.join("meta.ini"))
                .ok()
                .and_then(|b| MetaIni::parse(&b).ok());
            let seq = format!("{}-{}", std::process::id(), now_millis());
            let tmp = mods_dir.join(format!(".mossc-replace-{seq}"));
            let _ = mossc_vfs::remove_tree_fast(&tmp);
            match install_into_dest(prepared, &tmp, old_meta.as_ref(), on_progress) {
                Err(e) => {
                    let _ = mossc_vfs::remove_tree_fast(&tmp);
                    Err(e)
                }
                Ok(v) => {
                    if existed_before {
                        let backup = mods_dir.join(format!(".mossc-replace-old-{seq}"));
                        if let Err(e) = fs::rename(&dest, &backup) {
                            let _ = mossc_vfs::remove_tree_fast(&tmp);
                            return Err(format!("暂存旧模组目录失败：{e}"));
                        }
                        if let Err(e) = fs::rename(&tmp, &dest) {
                            let _ = fs::rename(&backup, &dest);
                            let _ = mossc_vfs::remove_tree_fast(&tmp);
                            return Err(format!("替换模组目录失败（已回滚）：{e}"));
                        }
                        let _ = mossc_vfs::remove_tree_fast(&backup);
                        Ok(v)
                    } else {
                        if let Err(e) = fs::rename(&tmp, &dest) {
                            let _ = mossc_vfs::remove_tree_fast(&tmp);
                            return Err(format!("写入模组目录失败：{e}"));
                        }
                        Ok(v)
                    }
                }
            }
        }
        InstallMode::New | InstallMode::Merge => {
            let created_new = !existed_before;
            match install_into_dest(prepared, &dest, None, on_progress) {
                Ok(v) => Ok(v),
                Err(e) => {
                    if created_new {
                        let _ = mossc_vfs::remove_tree_fast(&dest);
                    }
                    Err(e)
                }
            }
        }
    };
    match result {
        Ok((file_count, is_fomod)) => Ok(InstalledMod {
            install_name: final_name,
            dest_dir: dest,
            file_count,
            is_fomod,
            mode,
            existed_before,
        }),
        Err(e) => Err(e),
    }
}


/// 取消/清理预览 staging。
pub(crate) fn cleanup_staging(staging: &Path) {
    let _ = mossc_vfs::remove_tree_fast(staging);
}

/// 在后台线程清理 staging。大型封装包解压后可能有上万个文件，
/// 同步删除会阻塞界面线程造成“未响应/差点闪退”，所有界面路径都应使用本函数。
pub(crate) fn cleanup_staging_async(staging: PathBuf) {
    let _ = std::thread::Builder::new()
        .name("mossc-staging-cleanup".into())
        .spawn(move || cleanup_staging(&staging));
}

/// 启动时在后台清理上次异常退出遗留的安装暂存目录（`downloads/.mossc-*` 与旧版 `install_tmp`）。
/// 只快照当前已存在的目录并在后台线程删除，不阻塞首屏，也不会误删启动后新建的安装暂存。
pub(crate) fn cleanup_stale_work_dirs_async(
    downloads_dir: &Path,
    legacy_install_tmp: Option<PathBuf>,
) {
    let mut targets: Vec<PathBuf> = Vec::new();
    if let Some(legacy) = legacy_install_tmp {
        if legacy.is_dir() {
            targets.push(legacy);
        }
    }
    if let Ok(rd) = fs::read_dir(downloads_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            if name.starts_with(".mossc-") && path.is_dir() {
                targets.push(path);
            }
        }
    }
    if targets.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("mossc-stale-cleanup".into())
        .spawn(move || {
            for path in targets {
                let _ = mossc_vfs::remove_tree_fast(&path);
            }
        });
}

/// 由预览生成面向 UI 的数据。
pub(crate) fn preview_to_data(
    archive_name: &str,
    install_name: &str,
    conflict_with: Option<&str>,
    is_folder: bool,
    preview: &InstallPreviewLite,
) -> crate::model::InstallPreviewData {
    crate::model::InstallPreviewData {
        archive_name: archive_name.to_owned(),
        install_name: install_name.to_owned(),
        conflict_with: conflict_with.map(str::to_owned),
        is_folder,
        module_name: preview.module_name.clone(),
        is_fomod: preview.is_fomod,
        file_count: preview.file_count,
        summary: preview.summary.clone(),
        steps: preview
            .steps
            .iter()
            .map(|s| crate::model::InstallStepData {
                name: s.name.clone(),
                groups: s
                    .groups
                    .iter()
                    .map(|g| crate::model::InstallGroupData {
                        name: g.name.clone(),
                        rule: g.rule.clone(),
                        options: g
                            .options
                            .iter()
                            .map(|o| crate::model::InstallOptionData {
                                name: o.name.clone(),
                                description: o.description.clone(),
                                kind: o.kind.clone(),
                                selected: o.selected,
                                file_count: o.file_count,
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_kind_recognizes_zip_7z_rar_extensions() {
        assert_eq!(archive_kind_from_name("a.ZIP"), Some(ArchiveKind::Zip));
        assert_eq!(archive_kind_from_name("Pack.7z"), Some(ArchiveKind::SevenZ));
        assert_eq!(archive_kind_from_name("Mod.v2.RaR"), Some(ArchiveKind::Rar));
        assert_eq!(archive_kind_from_name("notes.txt"), None);
        assert!(is_supported_archive_name("mod.rar"));
        assert!(!is_supported_archive_name("mod.tar.gz"));
        assert_eq!(ArchiveKind::SevenZ.label(), "7Z");
    }

    fn em(name: &str, id: Option<&str>) -> ExistingMod {
        ExistingMod {
            name: name.to_owned(),
            nexus_id: id.map(str::to_owned),
        }
    }

    #[test]
    fn conflict_matches_by_nexus_id_even_after_rename() {
        let existing = vec![em("RenamedMod", Some("12345")), em("Other", Some("999"))];
        assert_eq!(
            conflict_for("OriginalName", Some("12345"), &existing).as_deref(),
            Some("RenamedMod")
        );
        assert_eq!(conflict_for("OriginalName", Some("777"), &existing), None);
    }

    #[test]
    fn conflict_identity_honors_nexus_id_and_manual_same_name() {
        let existing = vec![em("SameName", Some("111"))];
        // 手动安装同名封装包：即使来源元数据被推断出不同 N 网 ID，也必须按同名进入
        // 替换/覆盖/新增 选择，不能静默新增成 "-2"。
        assert_eq!(
            conflict_for("SameName", Some("222"), &existing).as_deref(),
            Some("SameName")
        );
        assert_eq!(
            conflict_for("SameName", None, &existing).as_deref(),
            Some("SameName")
        );
        assert_eq!(
            conflict_for("sameName", Some(""), &existing).as_deref(),
            Some("SameName")
        );
        assert_eq!(conflict_for("OtherName", None, &existing), None);
        assert_eq!(
            conflict_for("SameName", Some("111"), &existing).as_deref(),
            Some("SameName")
        );
    }

    #[test]
    fn same_name_wins_over_other_mod_source_id() {
        let existing = vec![em("T09-PGPatcher Output", None), em("Other", Some("42"))];
        assert_eq!(
            conflict_for("T09-PGPatcher Output", Some("42"), &existing).as_deref(),
            Some("T09-PGPatcher Output")
        );
    }

    #[test]
    fn conflict_duplicate_nexus_ids_prefer_same_target_name() {
        let existing = vec![em("CopyA", Some("55")), em("CopyB", Some("55"))];
        assert_eq!(
            conflict_for("CopyA", Some("55"), &existing).as_deref(),
            Some("CopyA")
        );
        assert_eq!(conflict_for("Any", Some("55"), &existing), None);
    }

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mossc-install-{tag}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let _ = mossc_vfs::remove_tree_fast(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plain_archive_strips_wrapper_folder_and_data_layer() {
        let root = temp_root("wrapper");
        fs::create_dir_all(root.join("Cool Mod-123-1-0/Data/textures/armor")).unwrap();
        fs::write(root.join("Cool Mod-123-1-0/Data/textures/armor/a.dds"), b"dds").unwrap();
        fs::write(root.join("Cool Mod-123-1-0/CoolMod.esp"), b"esp").unwrap();
        let ops = collect_plain_archive(&root).unwrap();
        let mut dests: Vec<&str> = ops.iter().map(|o| o.dest_rel.as_str()).collect();
        dests.sort();
        assert_eq!(dests, vec!["CoolMod.esp", "textures/armor/a.dds"]);
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn plain_archive_keeps_known_content_root_folder() {
        let root = temp_root("content-root");
        fs::create_dir_all(root.join("SKSE/Plugins")).unwrap();
        fs::write(root.join("SKSE/Plugins/engine_fixes.dll"), b"dll").unwrap();
        let ops = collect_plain_archive(&root).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].dest_rel, "SKSE/Plugins/engine_fixes.dll");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }

    #[test]
    fn plain_archive_keeps_unrecognized_single_folder_without_content_hint() {
        let root = temp_root("no-hint");
        fs::create_dir_all(root.join("Docs")).unwrap();
        fs::write(root.join("Docs/readme.txt"), b"txt").unwrap();
        let ops = collect_plain_archive(&root).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].dest_rel, "Docs/readme.txt");
        let _ = mossc_vfs::remove_tree_fast(&root);
    }
}
