//! 数据页：虚拟 Data 来源路径解析、文件实时预览与“添加为可执行程序”的路径解析。

use super::*;

/// 可由界面直接渲染的图片扩展名（GPUI 内置解码格式；DDS/TGA 等走二进制摘要）。
const PREVIEW_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "gif", "webp", "ico", "tif", "tiff",
];

/// 已知文本类扩展名（即使编码不是严格 UTF-8 也按文本预览，采用替换字符解码）。
const PREVIEW_TEXT_EXTS: &[&str] = &[
    "txt", "ini", "json", "xml", "toml", "yaml", "yml", "md", "csv", "log", "cfg", "conf",
    "bat", "cmd", "ps1", "lua", "psc", "frag", "vfx", "html", "htm", "css", "js", "ts",
    "nfo", "readme",
];

const PREVIEW_TEXT_LIMIT: usize = 64 * 1024;
const PREVIEW_HEX_LIMIT: usize = 256;

fn extension_lower(path: &str) -> String {
    path.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

fn hex_preview(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (row, chunk) in bytes.chunks(16).enumerate() {
        let mut hex_part = String::with_capacity(48);
        for byte in chunk {
            hex_part.push_str(&format!("{byte:02X} "));
        }
        let pad = 16usize.saturating_sub(chunk.len());
        for _ in 0..pad {
            hex_part.push_str("   ");
        }
        let ascii: String = chunk
            .iter()
            .map(|b| if b.is_ascii_graphic() || *b == b' ' { *b as char } else { '.' })
            .collect();
        out.push_str(&format!("{row:08X}  {hex_part} |{ascii}|\n"));
    }
    out
}

fn decode_text_lossy(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// 识别 BOM 并解码 UTF-8 / UTF-16 LE / UTF-16 BE 文本；无 BOM 返回 None。
fn decode_text_with_bom(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    let (rest, little_endian) = if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        (rest, true)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        (rest, false)
    } else {
        return None;
    };
    let units: Vec<u16> = rest
        .chunks_exact(2)
        .map(|pair| {
            if little_endian {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn looks_like_binary(bytes: &[u8]) -> bool {
    if bytes.iter().take(4096).any(|b| *b == 0) {
        return true;
    }
    if std::str::from_utf8(bytes).is_ok() {
        let control = bytes
            .iter()
            .filter(|b| **b < 0x09 || (**b > 0x0D && **b < 0x20))
            .count();
        return control * 50 > bytes.len().max(1);
    }
    true
}

impl AppService {
    /// 把虚拟 Data 相对路径 + 生效来源层解析为真实磁盘路径（含路径穿越防护）。
    pub(super) fn resolve_data_source_path(&self, path: &str, source: &str) -> Result<PathBuf, AppError> {
        let rel = path.trim().replace('\\', "/");
        if rel.is_empty()
            || rel.starts_with('/')
            || rel.contains(':')
            || rel.split('/').any(|seg| seg.is_empty() || seg == ".." || seg == ".")
        {
            return Err(AppError(format!("数据路径无效：{path}")));
        }
        let source = source.trim();
        if source.is_empty() {
            return Err(AppError("数据条目缺少来源信息，无法定位".into()));
        }
        let base = if source.eq_ignore_ascii_case("游戏本体") {
            self.game_dir.join("Data")
        } else if source.eq_ignore_ascii_case("Overwrite") {
            self.overwrite_dir.clone()
        } else if source == "缺失" {
            return Err(AppError("来源文件缺失，无法定位".into()));
        } else {
            self.mods_dir.join(source)
        };
        let rel_path = rel
            .split('/')
            .fold(PathBuf::new(), |acc, seg| acc.join(seg));
        Ok(base.join(rel_path))
    }

    /// 读取数据页文件实时预览快照（只读；不修改任何文件）。
    pub(super) fn cmd_load_data_preview(
        &mut self,
        path: String,
        source: String,
    ) -> Result<Vec<AppEvent>, AppError> {
        let full_path = self.resolve_data_source_path(&path, &source)?;
        let md = fs::metadata(&full_path)
            .map_err(|e| AppError(format!("读取数据文件失败：{}({e})", full_path.display())))?;
        if !md.is_file() {
            return Err(AppError(format!("目标不是文件：{}", full_path.display())));
        }
        let size = md.len();
        let modified = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| {
                format!(
                    "{} UTC",
                    UtcDateTime::from_unix_seconds(d.as_secs() as i64).format_iso()
                )
            });
        let ext = extension_lower(&path);
        let is_program = ext == "exe";
        let full_display = normalize_windows_path_str(&full_path.to_string_lossy());

        if PREVIEW_IMAGE_EXTS.contains(&ext.as_str()) {
            return Ok(vec![AppEvent::DataPreview(DataPreviewData {
                path,
                full_path: full_display,
                source,
                size,
                modified,
                kind: DataPreviewKind::Image,
                text: None,
                truncated: false,
                hex: None,
                note: None,
                is_program,
            })]);
        }

        let file = fs::File::open(&full_path)
            .map_err(|e| AppError(format!("打开数据文件失败：{e}")))?;
        let mut buf = Vec::new();
        file.take((PREVIEW_TEXT_LIMIT + 1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| AppError(format!("读取数据文件失败：{e}")))?;
        let truncated = buf.len() > PREVIEW_TEXT_LIMIT;
        if truncated {
            buf.truncate(PREVIEW_TEXT_LIMIT);
        }

        let known_text = PREVIEW_TEXT_EXTS.contains(&ext.as_str());
        let bom_text = decode_text_with_bom(&buf);
        let text_mode = if known_text {
            bom_text.is_some() || !buf.iter().take(4096).any(|b| *b == 0)
        } else {
            bom_text.is_some() || (!buf.is_empty() && !looks_like_binary(&buf))
        };
        if text_mode {
            let text = bom_text.unwrap_or_else(|| decode_text_lossy(&buf));
            // DDS 等图片格式若被当作二进制则不进入这里；文本按行展示。
            return Ok(vec![AppEvent::DataPreview(DataPreviewData {
                path,
                full_path: full_display,
                source,
                size,
                modified,
                kind: DataPreviewKind::Text,
                text: Some(text),
                truncated,
                hex: None,
                note: None,
                is_program,
            })]);
        }

        let hex_bytes = &buf[..buf.len().min(PREVIEW_HEX_LIMIT)];
        let note = if ext == "dds" {
            "DDS 贴图格式暂不支持内置图像预览，以下为文件头十六进制内容。".to_owned()
        } else if is_program {
            "Windows 可执行程序（.exe），以下为文件头十六进制内容；可在右键菜单中“添加为可执行程序”。".to_owned()
        } else if size > hex_bytes.len() as u64 {
            format!(
                "二进制文件，以下为文件头前 {} 字节的十六进制内容。",
                hex_bytes.len()
            )
        } else {
            "二进制文件，以下为完整十六进制内容。".to_owned()
        };
        Ok(vec![AppEvent::DataPreview(DataPreviewData {
            path,
            full_path: full_display,
            source,
            size,
            modified,
            kind: DataPreviewKind::Binary,
            text: None,
            truncated: false,
            hex: Some(hex_preview(hex_bytes)),
            note: Some(note),
            is_program,
        })])
    }

    /// 读取 Overwrite 输出层顶层条目（过滤符号链接并按名称不区分大小写排序），供“移动数据…”对话框使用。
    pub(super) fn cmd_load_overwrite_entries(&self) -> Result<Vec<AppEvent>, AppError> {
        let mut names: Vec<String> = fs::read_dir(&self.overwrite_dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        !e.file_type()
                            .map(|t| t.is_symlink())
                            .unwrap_or(true)
                    })
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default();
        names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        Ok(vec![AppEvent::OverwriteEntries { entries: names }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_preview_formats_rows_and_ascii() {
        let out = hex_preview(b"MZ\x90\x00abc");
        assert!(out.starts_with("00000000  4D 5A 90 00 61 62 63"), "{out}");
        assert!(out.contains("|MZ..abc|"), "{out}");
    }

    #[test]
    fn binary_and_text_heuristics() {
        assert!(looks_like_binary(b"\0\0\0"));
        assert!(looks_like_binary(&[0xFF, 0xFE, 0xFA]));
        assert!(!looks_like_binary(b"line1\r\nline2\r\n"));
        assert_eq!(extension_lower("Textures/A.DDS"), "dds");
        assert_eq!(decode_text_lossy(b"ok"), "ok");
    }

    #[test]
    fn bom_text_decoding_handles_utf8_and_utf16() {
        assert_eq!(
            decode_text_with_bom(b"\xEF\xBB\xBFhello").as_deref(),
            Some("hello")
        );
        let mut le = vec![0xFF, 0xFE];
        for unit in "天空".encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_text_with_bom(&le).as_deref(), Some("天空"));
        let mut be = vec![0xFE, 0xFF];
        for unit in "test".encode_utf16() {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_text_with_bom(&be).as_deref(), Some("test"));
        assert_eq!(decode_text_with_bom(b"plain"), None);
        assert_eq!(decode_text_lossy(b"\xEF\xBB\xBFabc"), "abc");
    }
}