//! `TextFile`：无损文本模型。
//!
//! 保留：
//! - BOM（无 / UTF-8 / UTF-16 LE / UTF-16 BE）；
//! - 每一行自己的行尾（CRLF / LF / CR，可混合）；
//! - 末行是否有换行符；
//! - 全部原始字符（逐字节往返）。
//!
//! 仅拒绝无法无损表示的输入：非法 UTF-8、UTF-16 奇数长度或孤立代理项。

use std::fmt;

/// 文件开头的字节顺序标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bom {
    None,
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Bom {
    /// BOM 对应的字节序列。
    pub fn bytes(self) -> &'static [u8] {
        match self {
            Bom::None => &[],
            Bom::Utf8 => &[0xEF, 0xBB, 0xBF],
            Bom::Utf16Le => &[0xFF, 0xFE],
            Bom::Utf16Be => &[0xFE, 0xFF],
        }
    }
}

/// 单行行尾样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnding {
    Crlf,
    Lf,
    Cr,
}

impl LineEnding {
    /// 行尾对应的字符串。
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Crlf => "\r\n",
            LineEnding::Lf => "\n",
            LineEnding::Cr => "\r",
        }
    }
}

/// 一行文本：内容不含行尾，行尾单独保存。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLine {
    pub text: String,
    pub ending: Option<LineEnding>,
}

/// 无损文本文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    bom: Bom,
    lines: Vec<TextLine>,
}

/// 文本解析错误（仅出现在无法无损表示时）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextError {
    InvalidUtf8(usize),
    OddUtf16Length,
    UnpairedSurrogate,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TextError::InvalidUtf8(at) => write!(f, "文本不是合法的 UTF-8（字节偏移 {at}）"),
            TextError::OddUtf16Length => write!(f, "UTF-16 文本字节数为奇数，无法解码"),
            TextError::UnpairedSurrogate => write!(f, "UTF-16 文本包含孤立代理项，无法无损解码"),
        }
    }
}

impl std::error::Error for TextError {}

impl TextFile {
    /// 空文档（无 BOM、无行）。
    pub fn empty() -> Self {
        Self {
            bom: Bom::None,
            lines: Vec::new(),
        }
    }

    /// 从原始字节解析；保证 `parse(bytes)?.to_bytes() == bytes`。
    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        let (bom, text) = decode_bytes(bytes)?;
        Ok(Self {
            bom,
            lines: split_lines(&text),
        })
    }

    /// 从 UTF-8 字符串构造（无 BOM，按字符串中的实际行尾拆分）。
    pub fn from_str(text: &str) -> Self {
        Self {
            bom: Bom::None,
            lines: split_lines(text),
        }
    }

    /// 编码回原始字节（与解析时逐字节一致）。
    pub fn to_bytes(&self) -> Vec<u8> {
        let text = self.to_text();
        let mut out = Vec::with_capacity(self.bom.bytes().len() + text.len());
        out.extend_from_slice(self.bom.bytes());
        match self.bom {
            Bom::Utf16Le => {
                for unit in text.encode_utf16() {
                    out.extend_from_slice(&unit.to_le_bytes());
                }
            }
            Bom::Utf16Be => {
                for unit in text.encode_utf16() {
                    out.extend_from_slice(&unit.to_be_bytes());
                }
            }
            Bom::None | Bom::Utf8 => out.extend_from_slice(text.as_bytes()),
        }
        out
    }

    /// 解码后的完整字符串（不含 BOM，含各行行尾）。
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for line in &self.lines {
            s.push_str(&line.text);
            if let Some(e) = line.ending {
                s.push_str(e.as_str());
            }
        }
        s
    }

    pub fn bom(&self) -> Bom {
        self.bom
    }

    pub fn set_bom(&mut self, bom: Bom) {
        self.bom = bom;
    }

    pub fn lines(&self) -> &[TextLine] {
        &self.lines
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// 最后一个有效行是否带行尾（空文档返回 false）。
    pub fn ends_with_newline(&self) -> bool {
        self.lines.last().is_some_and(|l| l.ending.is_some())
    }

    /// 文档的首个行尾样式；没有任何行尾时回退为 CRLF（标准文本文件约定）。
    pub fn default_ending(&self) -> LineEnding {
        self.lines
            .iter()
            .find_map(|l| l.ending)
            .unwrap_or(LineEnding::Crlf)
    }

    /// 若末行没有换行符，则补上指定行尾。
    pub fn ensure_final_newline(&mut self, eol: LineEnding) {
        if let Some(last) = self.lines.last_mut() {
            if last.ending.is_none() {
                last.ending = Some(eol);
            }
        }
    }

    pub fn line(&self, idx: usize) -> Option<&TextLine> {
        self.lines.get(idx)
    }

    pub fn line_text(&self, idx: usize) -> Option<&str> {
        self.lines.get(idx).map(|l| l.text.as_str())
    }

    /// 在末尾追加一行。
    pub fn push_line(&mut self, text: impl Into<String>, ending: Option<LineEnding>) {
        self.lines.push(TextLine {
            text: text.into(),
            ending,
        });
    }

    /// 在 `idx` 处插入一行（`idx > len` 时钳制到末尾）。
    pub fn insert_line(&mut self, idx: usize, text: impl Into<String>, ending: Option<LineEnding>) {
        let at = idx.min(self.lines.len());
        if at > 0 {
            let eol = self.default_ending();
            if let Some(prev) = self.lines.get_mut(at - 1) {
                if prev.ending.is_none() {
                    prev.ending = Some(eol);
                }
            }
        }
        self.lines.insert(
            at,
            TextLine {
                text: text.into(),
                ending,
            },
        );
    }

    /// 删除一行并返回它。
    pub fn remove_line(&mut self, idx: usize) -> Option<TextLine> {
        if idx < self.lines.len() {
            Some(self.lines.remove(idx))
        } else {
            None
        }
    }

    /// 替换某行文本，保留原行尾。
    pub fn replace_line_text(&mut self, idx: usize, text: impl Into<String>) -> bool {
        if let Some(line) = self.lines.get_mut(idx) {
            line.text = text.into();
            true
        } else {
            false
        }
    }
}

fn decode_bytes(bytes: &[u8]) -> Result<(Bom, String), TextError> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let rest = &bytes[3..];
        let text = std::str::from_utf8(rest)
            .map_err(|e| TextError::InvalidUtf8(e.valid_up_to() + 3))?;
        return Ok((Bom::Utf8, text.to_owned()));
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let rest = &bytes[2..];
        if rest.len() % 2 != 0 {
            return Err(TextError::OddUtf16Length);
        }
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16(&units).map_err(|_| TextError::UnpairedSurrogate)?;
        return Ok((Bom::Utf16Le, text));
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let rest = &bytes[2..];
        if rest.len() % 2 != 0 {
            return Err(TextError::OddUtf16Length);
        }
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        let text = String::from_utf16(&units).map_err(|_| TextError::UnpairedSurrogate)?;
        return Ok((Bom::Utf16Be, text));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| TextError::InvalidUtf8(e.valid_up_to()))?;
    Ok((Bom::None, text.to_owned()))
}

fn split_lines(s: &str) -> Vec<TextLine> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                let ending = if chars.peek() == Some(&'\n') {
                    chars.next();
                    LineEnding::Crlf
                } else {
                    LineEnding::Cr
                };
                lines.push(TextLine {
                    text: std::mem::take(&mut cur),
                    ending: Some(ending),
                });
            }
            '\n' => {
                lines.push(TextLine {
                    text: std::mem::take(&mut cur),
                    ending: Some(LineEnding::Lf),
                });
            }
            other => cur.push(other),
        }
    }
    if !cur.is_empty() {
        lines.push(TextLine {
            text: cur,
            ending: None,
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_bytes_roundtrip() {
        let tf = TextFile::parse(b"").unwrap();
        assert_eq!(tf.line_count(), 0);
        assert!(!tf.ends_with_newline());
        assert_eq!(tf.to_bytes(), b"");
    }

    #[test]
    fn crlf_roundtrip_is_byte_exact() {
        let src = b"# header\r\n+ModA\r\n-ModB_separator\r\n";
        let tf = TextFile::parse(src).unwrap();
        assert_eq!(tf.line_count(), 3);
        assert!(tf.ends_with_newline());
        assert_eq!(tf.default_ending(), LineEnding::Crlf);
        assert_eq!(tf.to_bytes(), src);
    }

    #[test]
    fn lf_and_cr_and_mixed_endings_roundtrip() {
        let src = b"a\nb\r\nc\rd";
        let tf = TextFile::parse(src).unwrap();
        assert_eq!(tf.line_count(), 4);
        assert_eq!(tf.line(0).unwrap().ending, Some(LineEnding::Lf));
        assert_eq!(tf.line(1).unwrap().ending, Some(LineEnding::Crlf));
        assert_eq!(tf.line(2).unwrap().ending, Some(LineEnding::Cr));
        assert_eq!(tf.line(3).unwrap().ending, None);
        assert!(!tf.ends_with_newline());
        assert_eq!(tf.to_bytes(), src);
    }

    #[test]
    fn utf8_bom_is_preserved() {
        let src = b"\xEF\xBB\xBF# MOSSC\r\n+Mod\r\n";
        let tf = TextFile::parse(src).unwrap();
        assert_eq!(tf.bom(), Bom::Utf8);
        assert_eq!(tf.line_count(), 2);
        assert_eq!(tf.line_text(0), Some("# MOSSC"));
        assert_eq!(tf.to_bytes(), src);
    }

    #[test]
    fn utf16le_with_bom_roundtrips() {
        let text = "中文行\r\n第二行\n";
        let mut src = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            src.extend_from_slice(&u.to_le_bytes());
        }
        let tf = TextFile::parse(&src).unwrap();
        assert_eq!(tf.bom(), Bom::Utf16Le);
        assert_eq!(tf.line_count(), 2);
        assert_eq!(tf.line_text(0), Some("中文行"));
        assert_eq!(tf.to_bytes(), src);
    }

    #[test]
    fn utf16be_with_bom_roundtrips() {
        let text = "# 注释\r\n+模组\r\n";
        let mut src = vec![0xFE, 0xFF];
        for u in text.encode_utf16() {
            src.extend_from_slice(&u.to_be_bytes());
        }
        let tf = TextFile::parse(&src).unwrap();
        assert_eq!(tf.bom(), Bom::Utf16Be);
        assert_eq!(tf.to_bytes(), src);
    }

    #[test]
    fn unicode_text_and_emoji_roundtrip() {
        let s = "+人物美化 ✨\r\n-前置_separator\r\n";
        let tf = TextFile::parse(s.as_bytes()).unwrap();
        assert_eq!(tf.line_text(0), Some("+人物美化 ✨"));
        assert_eq!(tf.to_bytes(), s.as_bytes());
    }

    #[test]
    fn trailing_newline_presence_is_distinguished() {
        let with = TextFile::parse(b"a\r\n").unwrap();
        let without = TextFile::parse(b"a").unwrap();
        assert!(with.ends_with_newline());
        assert!(!without.ends_with_newline());
        assert_ne!(with, without);
        assert_eq!(with.line_count(), 1);
        assert_eq!(without.line_count(), 1);
    }

    #[test]
    fn blank_lines_are_preserved() {
        let src = b"\r\n\r\n+Mod\r\n\r\n";
        let tf = TextFile::parse(src).unwrap();
        assert_eq!(tf.line_count(), 4);
        assert_eq!(tf.line_text(0), Some(""));
        assert_eq!(tf.line_text(3), Some(""));
        assert_eq!(tf.to_bytes(), src);
    }

    #[test]
    fn invalid_utf8_is_rejected_not_lossily_decoded() {
        assert!(matches!(
            TextFile::parse(&[0x61, 0xFF, 0x62]),
            Err(TextError::InvalidUtf8(1))
        ));
    }

    #[test]
    fn odd_utf16_length_is_rejected() {
        assert_eq!(
            TextFile::parse(&[0xFF, 0xFE, 0x41]),
            Err(TextError::OddUtf16Length)
        );
    }

    #[test]
    fn unpaired_surrogate_is_rejected() {
        // FF FE + 00 D8（LE 下的孤立高代理项 U+D800）+ 41 00
        assert_eq!(
            TextFile::parse(&[0xFF, 0xFE, 0x00, 0xD8, 0x41, 0x00]),
            Err(TextError::UnpairedSurrogate)
        );
    }

    #[test]
    fn ensure_final_newline_only_touches_missing_terminator() {
        let mut tf = TextFile::parse(b"+ModA\r\n+ModB").unwrap();
        tf.ensure_final_newline(LineEnding::Crlf);
        assert!(tf.ends_with_newline());
        assert_eq!(tf.to_bytes(), b"+ModA\r\n+ModB\r\n");
        let before = tf.clone();
        tf.ensure_final_newline(LineEnding::Lf);
        assert_eq!(tf, before);
    }

    #[test]
    fn insert_remove_replace_line_keep_endings() {
        let mut tf = TextFile::parse(b"a\nb").unwrap();
        tf.insert_line(1, "x", Some(LineEnding::Lf));
        assert_eq!(tf.to_bytes(), b"a\nx\nb");
        assert_eq!(tf.line_text(0), Some("a"));
        assert!(tf.replace_line_text(1, "y"));
        assert_eq!(tf.line_text(1), Some("y"));
        let removed = tf.remove_line(1).unwrap();
        assert_eq!(removed.text, "y");
        assert_eq!(tf.to_bytes(), b"a\nb");
        assert!(!tf.replace_line_text(9, "z"));
        assert!(tf.remove_line(9).is_none());
    }

    #[test]
    fn from_str_has_no_bom_and_uses_actual_endings() {
        let tf = TextFile::from_str("行1\n行2");
        assert_eq!(tf.bom(), Bom::None);
        assert_eq!(tf.default_ending(), LineEnding::Lf);
        assert_eq!(tf.to_text(), "行1\n行2");
    }

    #[test]
    fn switching_bom_changes_only_bom_bytes() {
        let mut tf = TextFile::parse(b"+Mod\r\n").unwrap();
        tf.set_bom(Bom::Utf8);
        assert_eq!(tf.to_bytes(), b"\xEF\xBB\xBF+Mod\r\n");
        tf.set_bom(Bom::None);
        assert_eq!(tf.to_bytes(), b"+Mod\r\n");
    }
}