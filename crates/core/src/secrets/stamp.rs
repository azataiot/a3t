use std::time::{SystemTime, UNIX_EPOCH};

// Sortable UTC time with milliseconds, so the newest version sorts last on
// every Mac: 20261203T004500.123Z
pub fn now() -> String {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    from_millis(since.as_millis() as i64)
}

pub fn from_millis(millis: i64) -> String {
    let secs = millis.div_euclid(1_000);
    let ms = millis.rem_euclid(1_000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}.{ms:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
    )
}

pub fn millis(stamp: &str) -> Option<i64> {
    let secs = epoch(stamp)?;
    let ms = match stamp.trim().split_once('.') {
        Some((_, rest)) => {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() != 3 {
                return None;
            }
            digits.parse::<i64>().ok()?
        }
        None => 0,
    };
    secs.checked_mul(1_000)?.checked_add(ms)
}

pub fn now_after(previous: Option<&str>) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let next_ms = match previous.and_then(millis) {
        Some(prev) if prev >= now_ms => prev.saturating_add(1),
        _ => now_ms,
    };
    let mut candidate = from_millis(next_ms);
    if let Some(prev_str) = previous
        && candidate.as_str() <= prev_str
    {
        candidate = from_millis(next_ms.saturating_add(1_000));
    }
    candidate
}

// Reads the stamps `now` writes, and ISO 8601 times such as frontmatter
// dates, as seconds since 1970 in UTC. A time with no offset is UTC.
pub fn epoch(stamp: &str) -> Option<i64> {
    let s = stamp.trim();
    let (date, rest, has_clock) = match s.split_once(['T', ' ']) {
        Some((date, rest)) => (date, rest, true),
        None => (s, "", false),
    };
    let date = date.replace('-', "");
    let y = number(&date, 0, 4)?;
    let m = number(&date, 4, 6)?;
    let d = number(&date, 6, 8)?;
    if date.len() != 8 || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != ':')
        .unwrap_or(rest.len());
    // A clock is compact (`0930`, `093000`) or extended (`09:30`, `09:30:00`),
    // never a mix of the two.
    let raw = &rest[..end];
    let colons_at: &[usize] = match raw.len() {
        5 => &[2],
        8 => &[2, 5],
        _ => &[],
    };
    let colons = raw.match_indices(':').map(|(i, _)| i);
    if !colons.eq(colons_at.iter().copied()) {
        return None;
    }
    let clock = raw.replace(':', "");
    let lengths: &[usize] = if has_clock { &[4, 6] } else { &[0] };
    if !lengths.contains(&clock.len()) {
        return None;
    }
    let h = number(&clock, 0, 2).unwrap_or(0);
    let min = number(&clock, 2, 4).unwrap_or(0);
    let sec = number(&clock, 4, 6).unwrap_or(0);
    if h > 23 || min > 59 || sec > 59 {
        return None;
    }
    let mut zone = &rest[end..];
    if let Some(fraction) = zone.strip_prefix('.') {
        zone = fraction.trim_start_matches(|c: char| c.is_ascii_digit());
        if zone.len() == fraction.len() {
            return None;
        }
    }
    let offset = match zone {
        "" | "Z" => 0,
        _ => {
            let sign = match zone.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let hhmm = match zone[1..].split_once(':') {
                Some((h, m)) if h.len() == 2 => format!("{h}{m}"),
                Some(_) => return None,
                None => zone[1..].to_string(),
            };
            if hhmm.len() != 4 {
                return None;
            }
            let (oh, om) = (number(&hhmm, 0, 2)?, number(&hhmm, 2, 4)?);
            if oh > 23 || om > 59 {
                return None;
            }
            sign * (oh * 3600 + om * 60)
        }
    };
    Some(days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60 + sec - offset)
}

fn number(text: &str, from: usize, to: usize) -> Option<i64> {
    let part = text.get(from..to)?;
    part.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| part.parse().ok())
        .flatten()
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// Howard Hinnant's civil-to-days algorithm.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// Howard Hinnant's days-to-civil algorithm.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::civil_from_days;

    #[test]
    fn stamps_read_back_as_seconds() {
        assert_eq!(super::epoch("19700101T000000.000Z"), Some(0));
        assert_eq!(super::epoch("20261203T093000.123Z"), Some(1_796_290_200));
        assert_eq!(super::epoch("2026-12-03T09:30:00Z"), Some(1_796_290_200));
        assert_eq!(super::epoch("2026-12-03"), Some(1_796_256_000));
        assert_eq!(super::epoch("soon"), None);
    }

    #[test]
    fn an_offset_moves_the_time_to_utc_and_a_wrong_date_is_refused() {
        assert_eq!(
            super::epoch("2026-12-03T12:30:00+03:00"),
            Some(1_796_290_200)
        );
        assert_eq!(
            super::epoch("2026-12-03T04:30:00-0500"),
            Some(1_796_290_200)
        );
        assert_eq!(super::epoch("2026-02-30"), None);
        assert_eq!(super::epoch("2026-13-01"), None);
        assert_eq!(super::epoch("20261203T250000.000Z"), None);
        assert_eq!(super::epoch("2024-02-29"), Some(1_709_164_800));
        assert_eq!(super::epoch("2026-12-03T12:00:00+00:60"), None);
        assert_eq!(super::epoch("2026-12-03T12:00:00+24:00"), None);
        assert_eq!(super::epoch("2026-12-03TZ"), None);
        assert_eq!(super::epoch("2026-12-03T"), None);
        assert_eq!(super::epoch("2026-12-03T12:34:56:"), None);
        assert_eq!(super::epoch("2026-12-03T12:34:56.Z"), None);
        assert_eq!(super::epoch("2026-12-03T1234:56"), None);
        assert_eq!(super::epoch("2026-12-03T12:3456"), None);
        assert_eq!(super::epoch("2026-12-03T09:30Z"), Some(1_796_290_200));
        assert_eq!(super::epoch("2026-12-03T12:34:56+03:00:"), None);
        assert_eq!(super::epoch("2026-12-03T12:34:56+0:300"), None);
    }

    #[test]
    fn days_map_to_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_790), (2026, 12, 3));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn millis_and_now_after_advance_across_day_boundary() {
        let end = "20261203T235959.999Z";
        let ms = super::millis(end).unwrap();
        assert_eq!(super::from_millis(ms), end);
        assert_eq!(super::from_millis(ms + 1), "20261204T000000.000Z");
        assert_eq!(
            super::now_after(Some("20990101T235959.999Z")),
            "20990102T000000.000Z"
        );
    }
}
