//! Skyrim Special Edition `.ess` 存档头与内嵌缩略图解析（只读）。
//!
//! 只解析存档头部的角色/地点/时间与 320×192 级别的 RGBA 缩略图；
//! 不解析后续的 FormID/脚本等数据。纯 Rust、零依赖。

use std::fs;
use std::io::{BufReader, Read};
use std::path::Path;

/// 解析出的存档头信息与缩略图（RGBA 像素，按行优先）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveHeader {
    pub player_name: String,
    pub level: u32,
    pub location: String,
    pub game_date: String,
    pub race: String,
    pub sex: u16,
    /// Windows FILETIME（100ns 自 1601-01-01 UTC）。
    pub filetime: u64,
    pub shot_width: u32,
    pub shot_height: u32,
    /// RGBA8 像素（长度 = width * height * 4）；无缩略图时为空。
    pub thumbnail_rgba: Vec<u8>,
}

/// 读取并解析 `.ess` 文件头（流式只读头部与缩略图区域，不把整份存档读入内存）。
pub fn parse_ess_file(path: &Path) -> Result<SaveHeader, String> {
    let len = fs::metadata(path)
        .map_err(|e| format!("读取存档失败：{e}"))?
        .len();
    if len < 40 {
        return Err("存档文件过短".into());
    }
    let file = fs::File::open(path).map_err(|e| format!("读取存档失败：{e}"))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    parse_ess_stream(&mut reader)
}

/// 解析 `.ess` 字节内容（只读）。
pub fn parse_ess(bytes: &[u8]) -> Result<SaveHeader, String> {
    const MAGIC: &[u8; 13] = b"TESV_SAVEGAME";
    if bytes.len() < 40 {
        return Err("存档文件过短".into());
    }
    if &bytes[..13] != MAGIC {
        return Err("不是《上古卷轴 5：特别版》的 .ess 存档（缺少 TESV_SAVEGAME 标记）".into());
    }
    let mut cursor = std::io::Cursor::new(bytes);
    parse_ess_stream(&mut cursor)
}

fn parse_ess_stream<R: Read>(reader: &mut R) -> Result<SaveHeader, String> {
    const MAGIC: &[u8; 13] = b"TESV_SAVEGAME";
    let mut magic = [0u8; 13];
    read_exact_or(reader, &mut magic)?;
    if &magic != MAGIC {
        return Err("不是《上古卷轴 5：特别版》的 .ess 存档（缺少 TESV_SAVEGAME 标记）".into());
    }
    let mut cur = Cursor::new(reader, 13);
    let _header_size = cur.u32()?;
    let _version = cur.u32()?;
    let _save_number = cur.u32()?;
    let player_name = cur.wstring()?;
    let level = cur.u32()?;
    let location = cur.wstring()?;
    let game_date = cur.wstring()?;
    let race = cur.wstring()?;
    let sex = cur.u16()?;
    let _cur_exp = cur.u32()?;
    let _lvl_up_exp = cur.u32()?;
    let filetime = cur.u64()?;
    let shot_width = cur.u32()?;
    let shot_height = cur.u32()?;
    let mut thumbnail_rgba = Vec::new();
    let pixels_len = (shot_width as usize)
        .checked_mul(shot_height as usize)
        .and_then(|n| n.checked_mul(4))
        .unwrap_or(0);
    if pixels_len > 0 && pixels_len <= 16 * 1024 * 1024 {
        // 不同运行时在宽高后可能有 2 字节填充；按 alpha 通道合理性选择起点。
        // 只读取缩略图区域（最多额外 2 字节），不触碰后续存档正文。
        let mut raw = vec![0u8; pixels_len.saturating_add(2)];
        let got = read_upto(cur.reader, &mut raw)?;
        let mut best: Option<(usize, usize)> = None;
        for extra in [0usize, 2usize] {
            if extra + pixels_len > got {
                continue;
            }
            let score = alpha_score(&raw[extra..extra + pixels_len]);
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((extra, score));
            }
        }
        if let Some((extra, score)) = best {
            if score * 10 >= (pixels_len / 4).max(1) * 6 {
                let slice = &raw[extra..extra + pixels_len];
                thumbnail_rgba.reserve(pixels_len);
                for px in slice.chunks_exact(4) {
                    // ESS 缩略图为 BGRA（或 RGBA）；统一成 RGBA，A 保留原值。
                    thumbnail_rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
        }
    }
    Ok(SaveHeader {
        player_name,
        level,
        location,
        game_date,
        race,
        sex,
        filetime,
        shot_width,
        shot_height,
        thumbnail_rgba,
    })
}

fn read_exact_or<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<(), String> {
    let mut got = 0usize;
    while got < buf.len() {
        match reader.read(&mut buf[got..]) {
            Ok(0) => return Err("存档头不完整".into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("存档头不完整".into()),
        }
    }
    Ok(())
}

/// 尽力读取最多 `buf.len()` 字节，返回实际读到的字节数（遇到 EOF 提前结束）。
fn read_upto<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<usize, String> {
    let mut got = 0usize;
    while got < buf.len() {
        match reader.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    Ok(got)
}

fn alpha_score(raw: &[u8]) -> usize {
    raw.chunks_exact(4)
        .take(2048)
        .filter(|px| px[3] >= 200)
        .count()
}

struct Cursor<'a, R: Read> {
    reader: &'a mut R,
    pos: usize,
}

impl<'a, R: Read> Cursor<'a, R> {
    fn new(reader: &'a mut R, pos: usize) -> Self {
        Self { reader, pos }
    }
    fn take_vec(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "存档头长度溢出".to_owned())?;
        let mut buf = vec![0u8; n];
        read_exact_or(self.reader, &mut buf)?;
        self.pos = end;
        Ok(buf)
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take_vec(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take_vec(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take_vec(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn wstring(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        if len > 4096 {
            return Err("存档字符串长度异常".into());
        }
        let b = self.take_vec(len)?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
}

/// 将 `SaveHeader.thumbnail_rgba` 编码为 24 位未压缩 BMP（GPUI 可直接显示）。
pub fn rgba_to_bmp(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || rgba.len() != w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    let row_raw = w.checked_mul(3)?;
    let row_stride = (row_raw + 3) & !3;
    let pixel_bytes = row_stride.checked_mul(h)?;
    let file_size = 54usize.checked_add(pixel_bytes)?;
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    let pad = row_stride - row_raw;
    for y in (0..h).rev() {
        let src_row = &rgba[y * w * 4..(y + 1) * w * 4];
        for px in src_row.chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        out.extend(std::iter::repeat_n(0u8, pad));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_wstring(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u16).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    fn sample_ess() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"TESV_SAVEGAME");
        b.extend_from_slice(&0u32.to_le_bytes()); // header size
        b.extend_from_slice(&12u32.to_le_bytes()); // version
        b.extend_from_slice(&7u32.to_le_bytes()); // save number
        push_wstring(&mut b, "龙裔");
        b.extend_from_slice(&42u32.to_le_bytes()); // level
        push_wstring(&mut b, "雪漫城");
        push_wstring(&mut b, "000.12.34");
        push_wstring(&mut b, "NordRace");
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(&100f32.to_le_bytes());
        b.extend_from_slice(&1_300_000_000_000_000_000u64.to_le_bytes());
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&[0, 0]); // 2 字节填充（真实存档常见）
        // BGRA 像素：左上蓝、右上红；左下绿、右下白
        b.extend_from_slice(&[255, 0, 0, 255]);
        b.extend_from_slice(&[0, 0, 255, 255]);
        b.extend_from_slice(&[0, 255, 0, 255]);
        b.extend_from_slice(&[255, 255, 255, 255]);
        b
    }

    #[test]
    fn parses_header_strings_and_thumbnail() {
        let b = sample_ess();
        let h = parse_ess(&b).unwrap();
        assert_eq!(h.player_name, "龙裔");
        assert_eq!(h.level, 42);
        assert_eq!(h.location, "雪漫城");
        assert_eq!(h.game_date, "000.12.34");
        assert_eq!(h.race, "NordRace");
        assert_eq!(h.sex, 1);
        assert_eq!((h.shot_width, h.shot_height), (2, 1));
        assert_eq!(
            h.thumbnail_rgba,
            vec![0, 0, 255, 255, 255, 0, 0, 255]
        );
    }

    #[test]
    fn converts_thumbnail_to_top_down_bmp() {
        let h = parse_ess(&sample_ess()).unwrap();
        let bmp = rgba_to_bmp(&h.thumbnail_rgba, h.shot_width, h.shot_height).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 54 + 8); // 2px * 3B = 6，对齐到 8
        // 24 位 BMP 像素顺序 BGR
        assert_eq!(&bmp[54..58], &[255, 0, 0, 0]);
    }

    #[test]
    fn rejects_non_ess_data() {
        assert!(parse_ess(b"not a save").is_err());
        assert!(parse_ess(&[0u8; 10]).is_err());
    }

    #[test]
    fn parses_file_streaming_without_requiring_trailing_body() {
        let mut bytes = sample_ess();
        let header_only_len = bytes.len();
        bytes.extend(std::iter::repeat_n(0xABu8, 2 * 1024 * 1024));
        let dir = crate::test_support::TempDir::new("save-stream");
        let path = dir.path().join("stream.ess");
        std::fs::write(&path, &bytes).unwrap();
        let h = parse_ess_file(&path).unwrap();
        assert_eq!(h.player_name, "龙裔");
        assert_eq!(h.level, 42);
        assert_eq!((h.shot_width, h.shot_height), (2, 1));
        assert_eq!(h.thumbnail_rgba, vec![0, 0, 255, 255, 255, 0, 0, 255]);
        // 仅头部（无后续正文）也能正确读取缩略图与字段。
        std::fs::write(&path, &bytes[..header_only_len]).unwrap();
        let trimmed = parse_ess_file(&path).unwrap();
        assert_eq!(trimmed.player_name, h.player_name);
        assert_eq!(trimmed.thumbnail_rgba, h.thumbnail_rgba);
    }
}