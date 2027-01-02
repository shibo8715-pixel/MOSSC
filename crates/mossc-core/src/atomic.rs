//! 写盘与备份：`AtomicStore`。
//!
//! 规则（见主文档 3.3）：
//! - 保存前先写同目录固定 `.autosave` 快照（保存的是**旧内容**），再写同目录临时文件，`sync_all` 后原子替换；
//! - 内容相同跳过写盘；失败不破坏原目标并清理临时文件；
//! - 只有显式调用 [`AtomicStore::backup`] 才生成带 UTC 时间戳的备份
//!   `<文件名>.<YYYYMMDD-HHMMSSZ>.bak`（同秒重名加 `-2`、`-3`…），每目标只保留最近 10 份；
//! - 清理只认严格格式，不动任何其它文件；
//! - UTC 时间戳使用纯算法实现（不引入 chrono）。

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 固定快照后缀。
pub const AUTOSAVE_SUFFIX: &str = ".autosave";
/// 每个目标保留的显式备份份数。
pub const KEEP_BACKUPS: usize = 10;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// UTC 日期时间（公历，无闰秒）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl UtcDateTime {
    /// 由 Unix 秒（可为负）换算 UTC 日期时间（纯算法）。
    pub fn from_unix_seconds(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        Self {
            year,
            month,
            day,
            hour: (rem / 3_600) as u32,
            minute: ((rem % 3_600) / 60) as u32,
            second: (rem % 60) as u32,
        }
    }

    /// 换算回 Unix 秒。
    pub fn to_unix_seconds(self) -> i64 {
        days_from_civil(self.year, self.month, self.day) * 86_400
            + i64::from(self.hour) * 3_600
            + i64::from(self.minute) * 60
            + i64::from(self.second)
    }

    /// 备份时间戳：`YYYYMMDD-HHMMSSZ`。
    pub fn format_compact(self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// 可读 ISO 形式：`YYYY-MM-DDTHH:MM:SSZ`。
    pub fn format_iso(self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// Unix 秒 → 备份时间戳字符串。
pub fn format_backup_stamp(unix_secs: i64) -> String {
    UtcDateTime::from_unix_seconds(unix_secs).format_compact()
}

/// 严格解析备份时间戳 `YYYYMMDD-HHMMSSZ`；非法日期/时间返回 `None`。
pub fn parse_backup_stamp(stamp: &str) -> Option<i64> {
    let b = stamp.as_bytes();
    if b.len() != 16 || b[8] != b'-' || b[15] != b'Z' {
        return None;
    }
    if !b[..8].iter().all(u8::is_ascii_digit) || !b[9..15].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> u32 {
        stamp[range].parse::<u32>().unwrap_or(u32::MAX)
    };
    let dt = UtcDateTime {
        year: num(0..4) as i32,
        month: num(4..6),
        day: num(6..8),
        hour: num(9..11),
        minute: num(11..13),
        second: num(13..15),
    };
    if !(1..=12).contains(&dt.month)
        || !(1..=31).contains(&dt.day)
        || dt.hour > 23
        || dt.minute > 59
        || dt.second > 59
    {
        return None;
    }
    // 往返校验，拒绝 20260230 这类不存在的日期
    let secs = dt.to_unix_seconds();
    if UtcDateTime::from_unix_seconds(secs) != dt {
        return None;
    }
    Some(secs)
}

/// 格里高利历天数 → (年, 月, 日)。
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    ((if m <= 2 { y + 1 } else { y }) as i32, m as u32, d as u32)
}

/// (年, 月, 日) → 格里高利历天数（1970-01-01 为 0）。
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 }); // [0, 11]
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// 一次保存的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// 内容相同，未写盘。
    Unchanged,
    /// 已写入目标；`autosave` 为旧内容快照路径（目标原不存在时为 `None`）。
    Written {
        autosave: Option<PathBuf>,
        bytes: usize,
    },
}

/// 原子写盘 / 快照 / 备份。
pub struct AtomicStore;

impl AtomicStore {
    /// 固定 `.autosave` 快照路径（同目录，文件名追加 `.autosave`）。
    pub fn autosave_path(path: &Path) -> PathBuf {
        let mut name = path.file_name().map(OsStr::to_os_string).unwrap_or_default();
        name.push(AUTOSAVE_SUFFIX);
        match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.join(name),
            _ => PathBuf::from(name),
        }
    }

    /// 保存文件：内容相同跳过；否则先写 `.autosave` 旧内容快照，再临时文件 + `sync_all` + 原子替换。
    pub fn save(path: &Path, bytes: &[u8]) -> io::Result<SaveOutcome> {
        let existing = match fs::read(path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if let Some(old) = &existing {
            if old == bytes {
                return Ok(SaveOutcome::Unchanged);
            }
        }
        let parent = parent_dir(path);
        fs::create_dir_all(&parent)?;
        let mut autosave = None;
        if let Some(old) = &existing {
            let ap = Self::autosave_path(path);
            atomic_replace(&ap, old)?;
            autosave = Some(ap);
        }
        atomic_replace(path, bytes)?;
        Ok(SaveOutcome::Written {
            autosave,
            bytes: bytes.len(),
        })
    }

    /// 显式备份：`<文件名>.<UTC>.bak`（同秒重名加 `-2`、`-3`…），随后只保留最近 [`KEEP_BACKUPS`] 份。
    /// 源文件不存在返回 `Ok(None)`。
    pub fn backup(path: &Path, unix_secs: i64) -> io::Result<Option<PathBuf>> {
        let data = match fs::read(path) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let parent = parent_dir(path);
        let file_name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "备份目标没有文件名"))?;
        let stamp = format_backup_stamp(unix_secs);
        let mut seq = 1u32;
        loop {
            let name = backup_file_name(file_name, &stamp, seq);
            let candidate = parent.join(name);
            if !candidate.exists() {
                atomic_replace(&candidate, &data)?;
                Self::prune_backups(path, KEEP_BACKUPS)?;
                return Ok(Some(candidate));
            }
            seq = seq
                .checked_add(1)
                .ok_or_else(|| io::Error::other("同秒备份序号溢出"))?;
        }
    }

    /// 清理某目标的旧备份，只保留最近 `keep` 份；只认严格格式的备份文件名。
    /// 返回删除的份数。
    pub fn prune_backups(path: &Path, keep: usize) -> io::Result<usize> {
        let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
            return Ok(0);
        };
        let parent = parent_dir(path);
        let mut found: Vec<(u64, i64, u32, PathBuf)> = Vec::new();
        let entries = match fs::read_dir(&parent) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else { continue };
            if let Some((secs, seq)) = parse_backup_name(file_name, name_str) {
                found.push((secs as u64, secs, seq, entry.path()));
            }
        }
        found.sort_by_key(|(_, secs, seq, _)| (*secs, *seq));
        let mut removed = 0usize;
        if found.len() > keep {
            let excess = found.len() - keep;
            for (_, _, _, p) in found.into_iter().take(excess) {
                if fs::remove_file(&p).is_ok() {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }

    /// 列出某目标的显式备份，按时间从旧到新排序。
    pub fn list_backups(path: &Path) -> io::Result<Vec<PathBuf>> {
        let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
            return Ok(Vec::new());
        };
        let parent = parent_dir(path);
        let mut found: Vec<(i64, u32, PathBuf)> = Vec::new();
        let entries = match fs::read_dir(&parent) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else { continue };
            if let Some((secs, seq)) = parse_backup_name(file_name, name_str) {
                found.push((secs, seq, entry.path()));
            }
        }
        found.sort_by_key(|(secs, seq, _)| (*secs, *seq));
        Ok(found.into_iter().map(|(_, _, p)| p).collect())
    }
}

/// 构造备份文件名：`<file>.<stamp>.bak`；`seq >= 2` 时为 `<file>.<stamp>-<seq>.bak`。
pub fn backup_file_name(file_name: &OsStr, stamp: &str, seq: u32) -> OsString {
    let mut name = file_name.to_os_string();
    name.push(".");
    name.push(stamp);
    if seq >= 2 {
        name.push(format!("-{seq}"));
    }
    name.push(".bak");
    name
}

/// 严格解析 `<file>.<YYYYMMDD-HHMMSSZ>[-N].bak`，返回 `(秒, 序号)`。
fn parse_backup_name(file_name: &str, candidate: &str) -> Option<(i64, u32)> {
    let rest = candidate.strip_prefix(file_name)?.strip_prefix('.')?;
    let stem = rest.strip_suffix(".bak")?;
    if stem.len() < 16 {
        return None;
    }
    let (stamp, suffix) = stem.split_at(16);
    let secs = parse_backup_stamp(stamp)?;
    if suffix.is_empty() {
        return Some((secs, 1));
    }
    let digits = suffix.strip_prefix('-')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seq: u32 = digits.parse().ok()?;
    if seq < 2 {
        return None;
    }
    Some((secs, seq))
}

fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// 同目录临时文件 + `sync_all` + 原子替换；失败清理临时文件，不破坏原目标。
fn atomic_replace(target: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = parent_dir(target);
    let base = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "目标路径没有文件名"))?;
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp_name = base.to_os_string();
    tmp_name.push(format!(".tmp-{}-{}", std::process::id(), n));
    let tmp_path = parent.join(tmp_name);

    let write_result = (|| -> io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp_path, target)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn epoch_zero_is_1970_01_01() {
        let dt = UtcDateTime::from_unix_seconds(0);
        assert_eq!((dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second), (1970, 1, 1, 0, 0, 0));
        assert_eq!(dt.format_compact(), "19700101-000000Z");
        assert_eq!(dt.format_iso(), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn known_timestamps_convert_both_ways() {
        // 2000-02-29T12:34:56Z = 951827696
        let dt = UtcDateTime::from_unix_seconds(951_827_696);
        assert_eq!((dt.year, dt.month, dt.day, dt.hour, dt.minute, dt.second), (2000, 2, 29, 12, 34, 56));
        assert_eq!(dt.to_unix_seconds(), 951_827_696);
        // 2026-12-25T00:00:00Z = 1798156800
        let dt2 = UtcDateTime::from_unix_seconds(1_798_156_800);
        assert_eq!((dt2.year, dt2.month, dt2.day), (2026, 12, 25));
        assert_eq!(dt2.format_compact(), "20261225-000000Z");
        assert_eq!(dt2.to_unix_seconds(), 1_798_156_800);
    }

    #[test]
    fn leap_year_rules_1900_2000_2100() {
        assert_eq!(UtcDateTime::from_unix_seconds(-2_208_988_800).format_compact(), "19000101-000000Z");
        assert_eq!(UtcDateTime::from_unix_seconds(4_102_444_800).format_compact(), "21000101-000000Z");
        // 2100-02-28 到 2100-03-01 之间没有 2 月 29 日
        let feb28 = UtcDateTime { year: 2100, month: 2, day: 28, hour: 0, minute: 0, second: 0 };
        let next = UtcDateTime::from_unix_seconds(feb28.to_unix_seconds() + 86_400);
        assert_eq!((next.month, next.day), (3, 1));
        // 2000 年是闰年
        let feb28_2000 = UtcDateTime { year: 2000, month: 2, day: 28, hour: 0, minute: 0, second: 0 };
        let next2 = UtcDateTime::from_unix_seconds(feb28_2000.to_unix_seconds() + 86_400);
        assert_eq!((next2.month, next2.day), (2, 29));
    }

    #[test]
    fn negative_seconds_and_roundtrip() {
        for secs in [-1i64, -86_401, -1_798_156_800, 1_798_156_800, 2_500_000_000] {
            let dt = UtcDateTime::from_unix_seconds(secs);
            assert_eq!(dt.to_unix_seconds(), secs);
        }
        assert_eq!(UtcDateTime::from_unix_seconds(-1).format_compact(), "19691231-235959Z");
    }

    #[test]
    fn parse_backup_stamp_accepts_valid_and_rejects_invalid() {
        assert_eq!(parse_backup_stamp("19700101-000000Z"), Some(0));
        assert_eq!(parse_backup_stamp("20261225-000000Z"), Some(1_798_156_800));
        for bad in [
            "20260230-000000Z",
            "20261301-000000Z",
            "20261225-240000Z",
            "20261225-006000Z",
            "20261225-000060Z",
            "2026122-000000Z",
            "20261225_000000Z",
            "abcdefgh-ijklmnZ",
            "",
        ] {
            assert_eq!(parse_backup_stamp(bad), None, "应拒绝：{bad}");
        }
    }

    #[test]
    fn autosave_path_is_fixed_sibling() {
        assert_eq!(
            AtomicStore::autosave_path(Path::new(r"D:\x\y\modlist.txt")),
            PathBuf::from(r"D:\x\y\modlist.txt.autosave")
        );
    }

    #[test]
    fn save_new_file_creates_target_without_autosave() {
        let dir = TempDir::new("atomic-new");
        let target = dir.path().join("modlist.txt");
        let out = AtomicStore::save(&target, b"+ModA\r\n").unwrap();
        assert_eq!(
            out,
            SaveOutcome::Written {
                autosave: None,
                bytes: 7
            }
        );
        assert_eq!(fs::read(&target).unwrap(), b"+ModA\r\n");
        assert!(!AtomicStore::autosave_path(&target).exists());
        // 无临时文件残留
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn save_existing_writes_autosave_snapshot_of_old_content_then_replaces() {
        let dir = TempDir::new("atomic-existing");
        let target = dir.path().join("plugins.txt");
        fs::write(&target, b"old-content").unwrap();
        let out = AtomicStore::save(&target, b"new-content").unwrap();
        match out {
            SaveOutcome::Written { autosave, bytes } => {
                assert_eq!(bytes, 11);
                let ap = autosave.expect("应有 autosave");
                assert_eq!(ap, AtomicStore::autosave_path(&target));
                assert_eq!(fs::read(&ap).unwrap(), b"old-content");
            }
            other => panic!("预期 Written，实际 {other:?}"),
        }
        assert_eq!(fs::read(&target).unwrap(), b"new-content");
    }

    #[test]
    fn save_identical_content_is_skipped_and_autosave_not_rewritten() {
        let dir = TempDir::new("atomic-same");
        let target = dir.path().join("meta.ini");
        fs::write(&target, b"same").unwrap();
        let ap = AtomicStore::autosave_path(&target);
        fs::write(&ap, b"previous-autosave").unwrap();
        let out = AtomicStore::save(&target, b"same").unwrap();
        assert_eq!(out, SaveOutcome::Unchanged);
        assert_eq!(fs::read(&ap).unwrap(), b"previous-autosave");
    }

    #[test]
    fn failed_save_leaves_target_intact_and_cleans_temp() {
        let dir = TempDir::new("atomic-fail");
        let target = dir.path().join("modlist.txt");
        fs::write(&target, b"original").unwrap();
        // 目标是目录时 rename 会失败
        let dir_target = dir.path().join("a_directory");
        fs::create_dir_all(dir_target.join("child")).unwrap();
        let res = AtomicStore::save(&dir_target, b"x");
        assert!(res.is_err());
        assert!(dir_target.is_dir());
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "临时文件应被清理");
        assert_eq!(fs::read(&target).unwrap(), b"original");
    }

    #[test]
    fn backup_creates_timestamped_file_and_missing_source_returns_none() {
        let dir = TempDir::new("atomic-backup");
        let target = dir.path().join("modlist.txt");
        assert_eq!(AtomicStore::backup(&target, 1_798_156_800).unwrap(), None);
        fs::write(&target, b"v1").unwrap();
        let b = AtomicStore::backup(&target, 1_798_156_800).unwrap().unwrap();
        assert_eq!(b.file_name().unwrap().to_str().unwrap(), "modlist.txt.20261225-000000Z.bak");
        assert_eq!(fs::read(&b).unwrap(), b"v1");
        assert_eq!(fs::read(&target).unwrap(), b"v1");
    }

    #[test]
    fn same_second_backups_get_numeric_suffixes() {
        let dir = TempDir::new("atomic-backup-seq");
        let target = dir.path().join("plugins.txt");
        fs::write(&target, b"v").unwrap();
        let b1 = AtomicStore::backup(&target, 100).unwrap().unwrap();
        let b2 = AtomicStore::backup(&target, 100).unwrap().unwrap();
        let b3 = AtomicStore::backup(&target, 100).unwrap().unwrap();
        assert_eq!(b1.file_name().unwrap().to_str().unwrap(), "plugins.txt.19700101-000140Z.bak");
        assert_eq!(b2.file_name().unwrap().to_str().unwrap(), "plugins.txt.19700101-000140Z-2.bak");
        assert_eq!(b3.file_name().unwrap().to_str().unwrap(), "plugins.txt.19700101-000140Z-3.bak");
    }

    #[test]
    fn backup_retention_keeps_latest_ten_and_ignores_other_files() {
        let dir = TempDir::new("atomic-prune");
        let target = dir.path().join("a.ini");
        fs::write(&target, b"v").unwrap();
        // 非严格格式文件必须保留
        fs::write(dir.path().join("a.ini.20261225-000000Z.bak.bak"), b"other").unwrap();
        fs::write(dir.path().join("a.ini.20261225-000000Z.txt"), b"other2").unwrap();
        fs::write(dir.path().join("a.ini.bak"), b"legacy").unwrap();
        fs::write(dir.path().join("b.ini.20261225-000000Z.bak"), b"other-target").unwrap();
        fs::write(dir.path().join("a.ini.autosave"), b"auto").unwrap();
        for i in 0..13i64 {
            let b = AtomicStore::backup(&target, 1_000 + i * 10).unwrap().unwrap();
            fs::write(&b, format!("v{i}")).unwrap();
        }
        let list = AtomicStore::list_backups(&target).unwrap();
        assert_eq!(list.len(), 10);
        // 最早的三份（1000/1010/1020）应被清掉；保留 1030(17:10) .. 1120(18:40)
        assert_eq!(list.first().unwrap().file_name().unwrap().to_str().unwrap(), "a.ini.19700101-001710Z.bak");
        assert_eq!(list.last().unwrap().file_name().unwrap().to_str().unwrap(), "a.ini.19700101-001840Z.bak");
        assert!(dir.path().join("a.ini.20261225-000000Z.bak.bak").exists());
        assert!(dir.path().join("a.ini.20261225-000000Z.txt").exists());
        assert!(dir.path().join("a.ini.bak").exists());
        assert!(dir.path().join("b.ini.20261225-000000Z.bak").exists());
        assert!(dir.path().join("a.ini.autosave").exists());
    }

    #[test]
    fn backup_name_parser_rejects_non_strict_forms() {
        assert_eq!(parse_backup_name("m.txt", "m.txt.20261225-000000Z.bak"), Some((1_798_156_800, 1)));
        assert_eq!(parse_backup_name("m.txt", "m.txt.20261225-000000Z-2.bak"), Some((1_798_156_800, 2)));
        assert_eq!(parse_backup_name("m.txt", "m.txt.20261225-000000Z-12.bak"), Some((1_798_156_800, 12)));
        for bad in [
            "m.txt.20261225-000000Z-1.bak",
            "m.txt.20261225-000000Z-02.bak",
            "m.txt.20261225-000000Z-.bak",
            "m.txt.20261225-000000Z-0.bak",
            "m.txt.20261225-000000Z-2.bak.bak",
            "m.txt.2026-12-25.bak",
            "other.txt.20261225-000000Z.bak",
            "m.txt.bak",
            "m.txt.20261225-000000Z-2.txt",
        ] {
            assert_eq!(parse_backup_name("m.txt", bad), None, "应拒绝：{bad}");
        }
    }

    #[test]
    fn backup_name_builder_matches_documented_format() {
        assert_eq!(backup_file_name(OsStr::new("x.txt"), "20261225-000000Z", 1), OsString::from("x.txt.20261225-000000Z.bak"));
        assert_eq!(backup_file_name(OsStr::new("x.txt"), "20261225-000000Z", 2), OsString::from("x.txt.20261225-000000Z-2.bak"));
    }
}