//! 时间换算工具：Unix 秒 → UTC 年月日时分秒（不引入外部时间库）。

/// 把 Unix 时间戳（秒，UTC）换算为 `(年, 月, 日, 时, 分, 秒)`。
pub fn unix_to_utc(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = (rem / 3_600) as u32;
    let minute = ((rem % 3_600) / 60) as u32;
    let second = (rem % 60) as u32;
    (year, month, day, hour, minute, second)
}

/// 公历日期换算（Howard Hinnant 的 civil_from_days 算法，以 1970-01-01 为第 0 天）。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 当前 UTC 时间戳（秒）。
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_known_dates_convert_correctly() {
        assert_eq!(unix_to_utc(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(unix_to_utc(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(unix_to_utc(1_700_000_000), (2023, 11, 14, 22, 13, 20));
        assert_eq!(unix_to_utc(1_798_502_400), (2026, 12, 29, 0, 0, 0));
    }
}