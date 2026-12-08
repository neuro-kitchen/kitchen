//! Moments read the way people say them, in the local time zone: `Today 14:17`,
//! `Yesterday 09:02`, `Dec 7 · 15:11`, `Dec 7 2025 · 15:11` (another year). For run lists, saved
//! files, history.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// `unix_secs` (UTC) as people read it, compared with today.
pub fn when(unix_secs: i64) -> String {
    when_at(unix_secs, Timestamp::now().as_second(), &TimeZone::system())
}

/// Whether `unix_secs` falls on today (local).
pub fn is_today(unix_secs: i64) -> bool {
    let tz = TimeZone::system();
    day(unix_secs, &tz) == day(Timestamp::now().as_second(), &tz)
}

fn day(unix_secs: i64, tz: &TimeZone) -> Option<Date> {
    Timestamp::from_second(unix_secs).ok().map(|t| t.to_zoned_datetime(tz.clone()).date())
}

fn when_at(unix_secs: i64, now: i64, tz: &TimeZone) -> String {
    let Ok(t) = Timestamp::from_second(unix_secs) else { return "—".into() };
    let z = t.to_zoned_datetime(tz.clone());
    let (d, today) = (z.date(), day(now, tz));
    let clock = z.strftime("%H:%M").to_string();
    match today {
        Some(n) if d == n => format!("Today {clock}"),
        Some(n) if n.yesterday().ok() == Some(d) => format!("Yesterday {clock}"),
        Some(n) if n.year() == d.year() => format!("{} · {clock}", z.strftime("%b %-d")),
        _ => format!("{} · {clock}", z.strftime("%b %-d %Y")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_read_against_today() {
        let tz = TimeZone::UTC;
        let now = 1_796_731_200; // 2026-12-08 12:00 UTC
        assert_eq!(when_at(now - 3600, now, &tz), "Today 11:00");
        assert_eq!(when_at(now - 86_400, now, &tz), "Yesterday 12:00");
        assert_eq!(when_at(now - 3 * 86_400, now, &tz), "Dec 5 · 12:00");
        assert_eq!(when_at(now - 400 * 86_400, now, &tz), "Nov 3 2025 · 12:00");
    }
}
