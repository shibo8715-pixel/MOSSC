//! Qt `QSettings` 风格的无损 INI 文档。
//!
//! 保留：
//! - 注释、空行、未知节、未知键、重复键的原样文本；
//! - BOM 与每行行尾；
//! - `@ByteArray(...)`、`@Variant(...)`、带引号字符串等 QSettings 值。
//!
//! 只有被显式修改的行会重新生成；其余行逐字节保留。
//!
//! 值编解码：
//! - [`decode_qsettings_value`]：`@ByteArray` → 字节串；`@Variant` → 原始字节；其余按字符串反转义；
//! - [`encode_qbytearray`]：字节 → `@ByteArray(...)`；
//! - [`encode_qstring`]：字符串 → QSettings 安全写法（必要时加引号并转义）。

use crate::text::{Bom, LineEnding, TextError, TextFile};

/// 解码后的 QSettings 值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QValue {
    String(String),
    ByteArray(Vec<u8>),
    Variant(Vec<u8>),
}

impl QValue {
    /// 统一转成字符串：`@ByteArray` 按字节解码（非法 UTF-8 用替换字符），`@Variant` 返回空串。
    pub fn as_string(&self) -> String {
        match self {
            QValue::String(s) => s.clone(),
            QValue::ByteArray(b) => String::from_utf8_lossy(b).into_owned(),
            QValue::Variant(_) => String::new(),
        }
    }

    /// 取原始字节（字符串按其 UTF-8 字节）。
    pub fn as_bytes(&self) -> Vec<u8> {
        match self {
            QValue::String(s) => s.as_bytes().to_vec(),
            QValue::ByteArray(b) | QValue::Variant(b) => b.clone(),
        }
    }
}

/// 解码 QSettings INI 的原始值文本。
pub fn decode_qsettings_value(raw: &str) -> QValue {
    let t = raw.trim();
    if let Some(inner) = t.strip_prefix("@ByteArray(").and_then(|s| s.strip_suffix(')')) {
        return QValue::ByteArray(unescape_bytes(inner));
    }
    if let Some(inner) = t.strip_prefix("@Variant(").and_then(|s| s.strip_suffix(')')) {
        return QValue::Variant(unescape_bytes(inner));
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return QValue::String(unescape_qstring(&t[1..t.len() - 1]));
    }
    QValue::String(unescape_qstring(t))
}

/// 字节串 → `@ByteArray(...)`（Qt 兼容转义：`\0`、`\\`、`\"`、不可打印字节 `\xHH`）。
pub fn encode_qbytearray(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() + 16);
    out.push_str("@ByteArray(");
    for &b in bytes {
        match b {
            0 => out.push_str("\\0"),
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            0x20..=0x7E => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push(')');
    out
}

/// 字符串 → QSettings 安全值文本（需要时加引号并转义）。
pub fn encode_qstring(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let needs_quotes = s.starts_with(char::is_whitespace)
        || s.ends_with(char::is_whitespace)
        || s.starts_with('@')
        || s.starts_with('[')
        || s.chars()
            .any(|c| matches!(c, ';' | ',' | '=' | '#' | '"' | '\\' | '\n' | '\r' | '\t') || c.is_control());
    if !needs_quotes {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\x{:04x}", unit));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 反转义字节串（`@ByteArray` / `@Variant` 内部）。
fn unescape_bytes(inner: &str) -> Vec<u8> {
    let bytes = inner.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b != b'\\' || i + 1 >= bytes.len() {
            out.push(b);
            i += 1;
            continue;
        }
        let next = bytes[i + 1];
        match next {
            b'0' => {
                out.push(0);
                i += 2;
            }
            b'a' => {
                out.push(0x07);
                i += 2;
            }
            b'b' => {
                out.push(0x08);
                i += 2;
            }
            b'f' => {
                out.push(0x0C);
                i += 2;
            }
            b'n' => {
                out.push(b'\n');
                i += 2;
            }
            b'r' => {
                out.push(b'\r');
                i += 2;
            }
            b't' => {
                out.push(b'\t');
                i += 2;
            }
            b'v' => {
                out.push(0x0B);
                i += 2;
            }
            b'\\' => {
                out.push(b'\\');
                i += 2;
            }
            b'"' => {
                out.push(b'"');
                i += 2;
            }
            b'\'' => {
                out.push(b'\'');
                i += 2;
            }
            b'x' => {
                let mut j = i + 2;
                let mut val: u32 = 0;
                let mut digits = 0;
                while j < bytes.len() && digits < 4 {
                    let Some(d) = (bytes[j] as char).to_digit(16) else {
                        break;
                    };
                    // 两位数的 \xHH 是字节；超过两位仅在紧跟十六进制数字时继续吃（本工程编码只用两位）。
                    val = (val << 4) | d;
                    digits += 1;
                    j += 1;
                }
                if digits == 0 {
                    out.push(b'x');
                    i += 2;
                } else if digits <= 2 {
                    out.push(val as u8);
                    i = j;
                } else {
                    // 4 位：按 UTF-8 字符编码写入字节
                    if let Some(ch) = char::from_u32(val) {
                        let mut buf = [0u8; 4];
                        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    }
                    i = j;
                }
            }
            other => {
                out.push(other);
                i += 2;
            }
        }
    }
    out
}

/// 反转义引号内字符串（`\xHH..` 最多 4 位十六进制按 Unicode 标量解释）。
fn unescape_qstring(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else {
            out.push('\\');
            break;
        };
        match next {
            '0' => out.push('\0'),
            'a' => out.push('\u{0007}'),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\u{000B}'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            'x' => {
                let mut val: u32 = 0;
                let mut digits = 0;
                while digits < 4 {
                    let Some(&peek) = chars.peek() else { break };
                    let Some(d) = peek.to_digit(16) else { break };
                    chars.next();
                    val = (val << 4) | d;
                    digits += 1;
                }
                if digits == 0 {
                    out.push('x');
                } else if let Some(ch) = char::from_u32(val) {
                    out.push(ch);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// INI 行的语义分类（原始文本仍单独保存）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IniKind {
    Section(String),
    Entry { key: String, value: String },
    Other,
}

/// 一行 INI：原始文本 + 行尾 + 分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniLine {
    pub raw: String,
    pub ending: Option<LineEnding>,
    pub kind: IniKind,
}

/// 无损 INI 文档。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniDoc {
    bom: Bom,
    lines: Vec<IniLine>,
}

impl IniDoc {
    /// 空文档。
    pub fn empty() -> Self {
        Self {
            bom: Bom::None,
            lines: Vec::new(),
        }
    }

    /// 从原始字节解析（保留全部原始行）。
    pub fn parse(bytes: &[u8]) -> Result<Self, TextError> {
        let tf = TextFile::parse(bytes)?;
        Ok(Self::from_text_file(&tf))
    }

    /// 从 UTF-8 字符串构造（无 BOM）。
    pub fn from_str(text: &str) -> Self {
        Self::from_text_file(&TextFile::from_str(text))
    }

    fn from_text_file(tf: &TextFile) -> Self {
        let lines = tf
            .lines()
            .iter()
            .map(|l| {
                let kind = classify_line(&l.text);
                IniLine {
                    raw: l.text.clone(),
                    ending: l.ending,
                    kind,
                }
            })
            .collect();
        Self {
            bom: tf.bom(),
            lines,
        }
    }

    /// 导出为无损文本模型。
    pub fn to_text_file(&self) -> TextFile {
        let mut tf = TextFile::empty();
        tf.set_bom(self.bom);
        for l in &self.lines {
            tf.push_line(l.raw.clone(), l.ending);
        }
        tf
    }

    /// 编码回字节（未修改时与输入逐字节一致）。
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_text_file().to_bytes()
    }

    pub fn bom(&self) -> Bom {
        self.bom
    }

    pub fn lines(&self) -> &[IniLine] {
        &self.lines
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// 文档默认行尾。
    pub fn default_ending(&self) -> LineEnding {
        self.to_text_file().default_ending()
    }

    /// 按出现顺序列出所有节名（不含未分节的顶层）。
    pub fn section_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for l in &self.lines {
            if let IniKind::Section(name) = &l.kind {
                if !out.contains(name) {
                    out.push(name.clone());
                }
            }
        }
        out
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.lines
            .iter()
            .any(|l| matches!(&l.kind, IniKind::Section(s) if s == section))
    }

    /// 节内所有键值（原始值文本，按文件顺序，含重复键）。`section` 为空串表示文件开头未分节的顶层。
    pub fn entries(&self, section: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut cur = "";
        for l in &self.lines {
            match &l.kind {
                IniKind::Section(s) => cur = s.as_str(),
                IniKind::Entry { key, value } if cur == section => {
                    out.push((key.clone(), value.clone()));
                }
                _ => {}
            }
        }
        out
    }

    /// 节内某键的全部原始值（重复键按出现顺序）。
    pub fn get_all_raw(&self, section: &str, key: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut cur = "";
        for l in &self.lines {
            match &l.kind {
                IniKind::Section(s) => cur = s.as_str(),
                IniKind::Entry { key: k, value } if cur == section && k == key => {
                    out.push(value.as_str());
                }
                _ => {}
            }
        }
        out
    }

    /// 某键第一个匹配的原始值文本。
    pub fn get_raw(&self, section: &str, key: &str) -> Option<&str> {
        self.get_all_raw(section, key).into_iter().next()
    }

    /// 某键第一个匹配的解码值。
    pub fn get_value(&self, section: &str, key: &str) -> Option<QValue> {
        self.get_raw(section, key).map(decode_qsettings_value)
    }

    /// 某键第一个匹配的字符串值（缺失返回 `None`）。
    pub fn get_string(&self, section: &str, key: &str) -> Option<String> {
        self.get_value(section, key).map(|v| v.as_string())
    }

    /// 设置某节某键的原始值文本：
    /// - 已有键：只替换该行 `=` 之后的内容，保留原键写法与行尾；
    /// - 节存在但键缺失：插到该节最后一个条目之后；
    /// - 节缺失：在文件末尾追加 `[section]` 与该条目。
    pub fn set_raw(&mut self, section: &str, key: &str, value_raw: &str) {
        // 定位节的起止范围
        let mut section_start: Option<usize> = None;
        let mut section_end: usize = self.lines.len();
        let mut cur = "";
        for (i, l) in self.lines.iter().enumerate() {
            match &l.kind {
                IniKind::Section(s) => {
                    if cur == section && section_start.is_some() && *s != section {
                        section_end = i;
                        break;
                    }
                    if s == section && section_start.is_none() {
                        section_start = Some(i);
                    }
                    cur = s.as_str();
                }
                _ => {}
            }
        }
        // 情况 1：已有键
        if let Some(start) = section_start {
            let mut cur2 = "";
            for l in self.lines.iter_mut() {
                match &l.kind {
                    IniKind::Section(s) => cur2 = s.as_str(),
                    IniKind::Entry { key: k, value } if cur2 == section && k == key => {
                        let prefix_len = l
                            .raw
                            .find('=')
                            .map(|p| p)
                            .unwrap_or_else(|| l.raw.len());
                        let prefix = l.raw[..prefix_len].to_owned();
                        let new_raw = format!("{prefix}={value_raw}");
                        l.raw = new_raw;
                        if let IniKind::Entry { value: v, .. } = &mut l.kind {
                            *v = value_raw.to_owned();
                        }
                        return;
                    }
                    _ => {}
                }
            }
            // 情况 2：节存在、键缺失 → 插到该节最后一个条目之后（没有条目则紧跟节标题）
            let insert_at = self.lines[start + 1..section_end]
                .iter()
                .rposition(|l| matches!(l.kind, IniKind::Entry { .. }))
                .map(|p| start + 1 + p + 1)
                .unwrap_or(start + 1);
            self.insert_entry_line(insert_at, key, value_raw);
            return;
        }
        // 情况 3：节缺失 → 追加节与条目
        let eol = self.default_ending();
        if let Some(last) = self.lines.last_mut() {
            if last.ending.is_none() {
                last.ending = Some(eol);
            }
        }
        self.lines.push(IniLine {
            raw: format!("[{section}]"),
            ending: Some(eol),
            kind: IniKind::Section(section.to_owned()),
        });
        self.lines.push(IniLine {
            raw: format!("{key}={value_raw}"),
            ending: Some(eol),
            kind: IniKind::Entry {
                key: key.to_owned(),
                value: value_raw.to_owned(),
            },
        });
    }

    /// 设置字符串值（自动经 [`encode_qstring`] 编码）。
    pub fn set_string(&mut self, section: &str, key: &str, value: &str) {
        self.set_raw(section, key, &encode_qstring(value));
    }

    /// 设置 `@ByteArray` 值。
    pub fn set_byte_array(&mut self, section: &str, key: &str, bytes: &[u8]) {
        self.set_raw(section, key, &encode_qbytearray(bytes));
    }

    /// 删除某节某键的第一个匹配行；返回是否删除。
    pub fn remove_key(&mut self, section: &str, key: &str) -> bool {
        let mut cur = "";
        let mut target = None;
        for (i, l) in self.lines.iter().enumerate() {
            match &l.kind {
                IniKind::Section(s) => cur = s.as_str(),
                IniKind::Entry { key: k, .. } if cur == section && k == key => {
                    target = Some(i);
                    break;
                }
                _ => {}
            }
        }
        if let Some(i) = target {
            self.lines.remove(i);
            true
        } else {
            false
        }
    }

    /// 删除某节内所有同名键；返回删除条数。
    pub fn remove_all(&mut self, section: &str, key: &str) -> usize {
        let mut cur = String::new();
        let mut before = self.lines.len();
        self.lines.retain(|l| match &l.kind {
            IniKind::Section(s) => {
                cur = s.clone();
                true
            }
            IniKind::Entry { key: k, .. } => !(cur == section && k == key),
            IniKind::Other => true,
        });
        before -= self.lines.len();
        before
    }

    fn insert_entry_line(&mut self, at: usize, key: &str, value_raw: &str) {
        let eol = self.default_ending();
        if at > 0 {
            if let Some(prev) = self.lines.get_mut(at - 1) {
                if prev.ending.is_none() {
                    prev.ending = Some(eol);
                }
            }
        }
        self.lines.insert(
            at,
            IniLine {
                raw: format!("{key}={value_raw}"),
                ending: Some(eol),
                kind: IniKind::Entry {
                    key: key.to_owned(),
                    value: value_raw.to_owned(),
                },
            },
        );
    }
}

fn classify_line(raw: &str) -> IniKind {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
        return IniKind::Other;
    }
    if trimmed.len() >= 2 && trimmed.starts_with('[') && trimmed.ends_with(']') {
        return IniKind::Section(trimmed[1..trimmed.len() - 1].trim().to_owned());
    }
    if let Some(eq) = raw.find('=') {
        let key = raw[..eq].trim();
        if !key.is_empty() && !key.starts_with(';') && !key.starts_with('#') {
            return IniKind::Entry {
                key: key.to_owned(),
                value: raw[eq + 1..].to_owned(),
            };
        }
    }
    IniKind::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "[General]\r\n\
gameName=Skyrim Special Edition\r\n\
selected_profile=@ByteArray(UK)\r\n\
gamePath=@ByteArray(D:\\\\GameRoot\\\\StockGame)\r\n\
version=2.5.2\r\n\
\r\n\
[customExecutables]\r\n\
size=2\r\n\
1\\title=SKSE\r\n\
1\\binary=D:/GameRoot/StockGame/skse64_loader.exe\r\n\
1\\arguments=\r\n\
1\\workingDirectory=D:\\\\GameRoot\\\\StockGame\r\n\
2\\title=中文 工具\r\n\
2\\binary=D:/工具/run.exe\r\n";

    #[test]
    fn sample_roundtrips_byte_exact() {
        let doc = IniDoc::from_str(SAMPLE);
        assert_eq!(doc.to_bytes(), SAMPLE.as_bytes());
    }

    #[test]
    fn bom_and_endings_are_preserved() {
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice(b"[A]\nkey=1\r\nother=2\r");
        let doc = IniDoc::parse(&raw).unwrap();
        assert_eq!(doc.bom(), Bom::Utf8);
        assert_eq!(doc.to_bytes(), raw);
        assert_eq!(doc.default_ending(), LineEnding::Lf);
    }

    #[test]
    fn decode_byte_array_and_backslash_path() {
        let v = decode_qsettings_value("@ByteArray(UK)");
        assert_eq!(v, QValue::ByteArray(b"UK".to_vec()));
        assert_eq!(v.as_string(), "UK");
        let p = decode_qsettings_value("@ByteArray(D:\\\\GameRoot\\\\StockGame)");
        assert_eq!(p.as_string(), r"D:\GameRoot\StockGame");
    }

    #[test]
    fn decode_variant_keeps_bytes() {
        let v = decode_qsettings_value(r"@Variant(\0\0\0\x43\0\xff\xff\0\0)");
        match v {
            QValue::Variant(b) => {
                assert_eq!(b.len(), 9);
                assert_eq!(b[3], 0x43);
                assert_eq!(b[5], 0xFF);
            }
            other => panic!("应为 Variant，实际 {other:?}"),
        }
    }

    #[test]
    fn decode_quoted_string_and_escapes() {
        assert_eq!(
            decode_qsettings_value("\"-1,\""),
            QValue::String("-1,".to_owned())
        );
        assert_eq!(
            decode_qsettings_value("\"a\\nb\\t\\\"c\\\"\\\\d\""),
            QValue::String("a\nb\t\"c\"\\d".to_owned())
        );
        assert_eq!(
            decode_qsettings_value("\"\\x4e2d\\x6587\""),
            QValue::String("中文".to_owned())
        );
    }

    #[test]
    fn encode_qstring_plain_and_quoted() {
        assert_eq!(encode_qstring("1.2.3"), "1.2.3");
        assert_eq!(encode_qstring("中文备注：无需引号"), "中文备注：无需引号");
        assert_eq!(encode_qstring("a,b"), "\"a,b\"");
        assert_eq!(encode_qstring("a;b"), "\"a;b\"");
        assert_eq!(encode_qstring(" 前后空格 "), "\" 前后空格 \"");
        assert_eq!(encode_qstring("he said \"hi\""), "\"he said \\\"hi\\\"\"");
        assert_eq!(encode_qstring("line1\nline2"), "\"line1\\nline2\"");
        assert_eq!(encode_qstring("@Variant(x)"), "\"@Variant(x)\"");
        assert_eq!(encode_qstring(""), "");
    }

    #[test]
    fn qstring_encoding_roundtrips_through_decode() {
        for s in [
            "1.2.3",
            "-1,",
            "a=b;c#d",
            " 前后空格 ",
            "he said \"hi\" \\ ok",
            "line1\nline2\ttab",
            "中文备注，带逗号",
            "@ByteArray(fake)",
            "[General]",
            "控制字符\u{0007}结束",
        ] {
            let enc = encode_qstring(s);
            let dec = decode_qsettings_value(&enc);
            assert_eq!(dec, QValue::String(s.to_owned()), "编码={enc}");
        }
    }

    #[test]
    fn qbytearray_encoding_roundtrips() {
        let data: Vec<u8> = (0u8..=255).collect();
        let enc = encode_qbytearray(&data);
        assert!(enc.starts_with("@ByteArray(") && enc.ends_with(')'));
        let dec = decode_qsettings_value(&enc);
        assert_eq!(dec.as_bytes(), data);
    }

    #[test]
    fn get_values_and_sections() {
        let doc = IniDoc::from_str(SAMPLE);
        assert_eq!(
            doc.section_names(),
            vec!["General".to_owned(), "customExecutables".to_owned()]
        );
        assert_eq!(
            doc.get_string("General", "gameName").as_deref(),
            Some("Skyrim Special Edition")
        );
        assert_eq!(
            doc.get_string("General", "selected_profile").as_deref(),
            Some("UK")
        );
        assert_eq!(
            doc.get_string("General", "gamePath").as_deref(),
            Some(r"D:\GameRoot\StockGame")
        );
        assert_eq!(
            doc.get_string("customExecutables", "1\\title").as_deref(),
            Some("SKSE")
        );
        assert_eq!(
            doc.get_string("customExecutables", "2\\title").as_deref(),
            Some("中文 工具")
        );
        assert!(doc.get_raw("General", "missing").is_none());
        assert!(doc.has_section("customExecutables"));
        assert!(!doc.has_section("Nope"));
    }

    #[test]
    fn unknown_sections_keys_comments_duplicates_are_kept() {
        let src = "; 顶部注释\r\n[General]\r\nnotes=第一份\r\nnotes=第二份\r\nunknownKey=xyz\r\n[私密节]\r\nMod%20Reference%20Data\\nexus_key=secret\r\n";
        let mut doc = IniDoc::from_str(src);
        assert_eq!(doc.get_all_raw("General", "notes"), vec!["第一份", "第二份"]);
        doc.set_raw("General", "notes", "改后");
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert!(out.contains("notes=改后\r\nnotes=第二份\r\n"));
        assert!(out.contains("[私密节]\r\nMod%20Reference%20Data\\nexus_key=secret\r\n"));
        assert!(out.starts_with("; 顶部注释\r\n"));
    }

    #[test]
    fn set_existing_key_changes_only_that_line() {
        let mut doc = IniDoc::from_str(SAMPLE);
        doc.set_string("General", "version", "3.0.0");
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert!(out.contains("version=3.0.0\r\n"));
        assert!(out.contains("selected_profile=@ByteArray(UK)\r\n"));
        assert_eq!(out.matches("version=").count(), 1);
    }

    #[test]
    fn set_missing_key_inserts_after_last_entry_of_section() {
        let mut doc = IniDoc::from_str(SAMPLE);
        doc.set_string("General", "language", "zh_CN");
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        let expected = "version=2.5.2\r\nlanguage=zh_CN\r\n\r\n[customExecutables]\r\n";
        assert!(out.contains(expected), "实际：{out}");
        assert_eq!(doc.get_string("General", "language").as_deref(), Some("zh_CN"));
    }

    #[test]
    fn set_missing_section_appends_at_end_and_keeps_final_newline() {
        let mut doc = IniDoc::from_str("[General]\nversion=1");
        doc.set_string("custom_overwrites", "Pandora", "T06-Pandora Output");
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert_eq!(
            out,
            "[General]\nversion=1\n[custom_overwrites]\nPandora=T06-Pandora Output\n"
        );
    }

    #[test]
    fn set_on_empty_doc_creates_section() {
        let mut doc = IniDoc::empty();
        doc.set_raw("General", "LocalSaves", "true");
        let out = String::from_utf8(doc.to_bytes()).unwrap();
        assert_eq!(out, "[General]\r\nLocalSaves=true\r\n");
    }

    #[test]
    fn remove_key_removes_only_first_match() {
        let mut doc = IniDoc::from_str("[A]\r\nk=1\r\nk=2\r\nkeep=3\r\n");
        assert!(doc.remove_key("A", "k"));
        assert_eq!(doc.get_all_raw("A", "k"), vec!["2"]);
        assert!(doc.remove_key("A", "k"));
        assert!(doc.get_all_raw("A", "k").is_empty());
        assert!(!doc.remove_key("A", "k"));
        assert_eq!(doc.get_raw("A", "keep"), Some("3"));
    }

    #[test]
    fn remove_all_removes_duplicates_in_section_only() {
        let mut doc = IniDoc::from_str("[A]\r\nk=1\r\nk=2\r\n[B]\r\nk=3\r\n");
        assert_eq!(doc.remove_all("A", "k"), 2);
        assert_eq!(doc.get_raw("A", "k"), None);
        assert_eq!(doc.get_raw("B", "k"), Some("3"));
    }

    #[test]
    fn duplicate_keys_first_value_wins() {
        let doc = IniDoc::from_str("[A]\r\nk=first\r\nk=second\r\n");
        assert_eq!(doc.get_raw("A", "k"), Some("first"));
        assert_eq!(doc.get_all_raw("A", "k"), vec!["first", "second"]);
    }

    #[test]
    fn top_level_entries_before_any_section_are_addressable() {
        let doc = IniDoc::from_str("orphan=1\r\n[Sec]\r\nk=2\r\n");
        assert_eq!(doc.get_raw("", "orphan"), Some("1"));
        assert_eq!(doc.get_string("", "orphan").as_deref(), Some("1"));
    }

    #[test]
    fn entries_lists_only_requested_section_in_order() {
        let doc = IniDoc::from_str(SAMPLE);
        let general = doc.entries("General");
        let keys: Vec<&str> = general.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            vec!["gameName", "selected_profile", "gamePath", "version"]
        );
        let exes = doc.entries("customExecutables");
        assert_eq!(exes.len(), 7); // size + 1\ 的 4 键 + 2\ 的 2 键
    }

    #[test]
    fn set_byte_array_roundtrips() {
        let mut doc = IniDoc::empty();
        doc.set_byte_array("General", "gamePath", br"D:\GameRoot\StockGame");
        let raw = doc.get_raw("General", "gamePath").unwrap();
        assert!(raw.starts_with("@ByteArray("));
        assert_eq!(
            doc.get_string("General", "gamePath").as_deref(),
            Some(r"D:\GameRoot\StockGame")
        );
    }
}