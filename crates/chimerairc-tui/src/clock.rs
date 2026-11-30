//! Time of day for the chat lines: the IRCv3 `server-time` of a message (UTC) shown in local time.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch, now.
pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `HH:MM` now, in local time.
pub fn now_hhmm() -> String {
    hhmm(now())
}

/// `HH:MM` in local time for a server-time stamp such as `2024-05-05T10:00:00.000Z` (`None` if it is not one).
pub fn iso_to_hhmm(iso: &str) -> Option<String> {
    parse_iso(iso).map(hhmm)
}

/// `HH:MM` in local time for a count of seconds since the epoch.
pub fn hhmm(epoch: i64) -> String {
    let local = epoch + local_offset(epoch);
    let secs = local.rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// Seconds since the epoch for `YYYY-MM-DDTHH:MM:SS[.fff]Z`.
fn parse_iso(iso: &str) -> Option<i64> {
    let b = iso.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || !(b[10] == b'T' || b[10] == b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |a: usize, z: usize| iso.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// (`libc::time_t` is flagged on musl because it will become 64-bit on every platform; on the 64-bit targets we build
// for it already is, so the cast is exact)
#[cfg(unix)]
#[allow(deprecated)]
fn local_offset(epoch: i64) -> i64 {
    let t = epoch as libc::time_t;
    // SAFETY: `tm` is plain data and `localtime_r` only writes into it.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

#[cfg(not(unix))]
fn local_offset(_epoch: i64) -> i64 {
    0 // UTC where the local zone is not looked up
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_time_is_parsed() {
        assert_eq!(parse_iso("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_iso("2000-02-29T12:30:45Z"), Some(951_827_445));
        assert_eq!(parse_iso("2024-05-05T10:00:00.000Z"), Some(1_714_903_200));
        for bad in ["", "yesterday", "2024-13-05T10:00:00Z", "2024-05-05T25:00:00Z", "2024/05/05 10:00:00"] {
            assert_eq!(parse_iso(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn times_have_two_digits() {
        let s = hhmm(1_714_903_200);
        assert_eq!(s.len(), 5);
        assert_eq!(s.as_bytes()[2], b':');
        assert!(iso_to_hhmm("2024-05-05T10:00:00.000Z").is_some());
    }

    #[cfg(not(unix))]
    #[test]
    fn utc_where_no_zone_is_known() {
        assert_eq!(iso_to_hhmm("2024-05-05T10:07:00Z").unwrap(), "10:07");
    }
}
