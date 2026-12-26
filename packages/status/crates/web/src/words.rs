//! Numbers and times as people read them.

use jiff::{SignedDuration, Timestamp, tz::TimeZone};

/// "now", "5 min ago", "3 h ago", "yesterday", "4 days ago", "12 Nov"
pub fn ago(at: Timestamp, now: Timestamp) -> String {
    let passed = now.duration_since(at);
    match (passed.as_mins(), passed.as_hours()) {
        (i64::MIN..=0, _) => "now".to_owned(),
        (minutes, 0) => format!("{minutes} min ago"),
        (_, hours @ 1..24) => format!("{hours} h ago"),
        (_, 24..48) => "yesterday".to_owned(),
        (_, hours @ 48..336) => format!("{} days ago", hours / 24),
        _ => date(at, now),
    }
}

/// "today", "tomorrow", "Friday", "12 Nov", "12 Nov 2027"
pub fn date(at: Timestamp, now: Timestamp) -> String {
    date_in(at, now, TimeZone::system())
}

fn date_in(at: Timestamp, now: Timestamp, zone: TimeZone) -> String {
    let day = at.to_zoned(zone.clone()).date();
    let today = now.to_zoned(zone).date();
    let days = today.until(day).map_or(i32::MAX, |s| s.get_days());
    match days {
        0 => "today".to_owned(),
        1 => "tomorrow".to_owned(),
        2..=6 => day.strftime("%A").to_string(),
        _ if day.year() == today.year() || (0..180).contains(&days) => day.strftime("%-d %b").to_string(),
        _ => day.strftime("%-d %b %Y").to_string(),
    }
}

/// "less than a minute", "12 min", "2 h 5 min", "3 days"
pub fn duration(time: SignedDuration) -> String {
    let minutes = (time.as_secs() + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "less than a minute".to_owned(),
        (0, m) => format!("{m} min"),
        (h, 0) if h < 48 => format!("{h} h"),
        (h, m) if h < 10 => format!("{h} h {m} min"),
        (h, _) if h < 48 => format!("{h} h"),
        (h, _) => format!("{} days", h / 24),
    }
}

/// "1:02:03", "4:05"
pub fn clock(time: SignedDuration) -> String {
    let s = time.as_secs().max(0);
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// "1.4 GB", in thousands as disks and downloads are sold
pub fn bytes(n: u64) -> String {
    let mut size = n as f64;
    let mut unit = "B";
    for next in ["kB", "MB", "GB", "TB"] {
        if size < 999.5 {
            break;
        }
        size /= 1000.0;
        unit = next;
    }
    if size < 9.95 && unit != "B" {
        format!("{size:.1} {unit}")
    } else {
        format!("{size:.0} {unit}")
    }
}

/// "12 Mbit/s"
pub fn bitrate(bits: i64) -> String {
    let mbit = bits as f64 / 1e6;
    if mbit < 9.95 {
        format!("{mbit:.1} Mbit/s")
    } else {
        format!("{mbit:.0} Mbit/s")
    }
}

pub fn percent(part: f64) -> String {
    // Not "100%" before it is
    format!("{}%", (part * 100.0).floor().clamp(0.0, 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn times() {
        let now = at("2026-12-26T12:00:00Z");
        let cases = [
            ("2026-12-26T12:00:30Z", "now"),
            ("2026-12-26T11:55:00Z", "5 min ago"),
            ("2026-12-26T09:00:00Z", "3 h ago"),
            ("2026-12-25T10:00:00Z", "yesterday"),
            ("2026-12-20T12:00:00Z", "6 days ago"),
        ];
        for (then, text) in cases {
            assert_eq!(ago(at(then), now), text);
        }
        let date = |then: &str| date_in(at(then), now, TimeZone::UTC);
        assert_eq!(date("2026-12-27T01:00:00Z"), "tomorrow");
        assert_eq!(date("2026-12-29T01:00:00Z"), "Tuesday");
        assert_eq!(date("2027-02-05T01:00:00Z"), "5 Feb");
        assert_eq!(date("2027-11-05T01:00:00Z"), "5 Nov 2027");
        assert_eq!(date("2026-03-05T01:00:00Z"), "5 Mar");
    }

    #[test]
    fn numbers() {
        assert_eq!(duration(SignedDuration::from_secs(20)), "less than a minute");
        assert_eq!(duration(SignedDuration::from_secs(7500)), "2 h 5 min");
        assert_eq!(duration(SignedDuration::from_hours(80)), "3 days");
        assert_eq!(clock(SignedDuration::from_secs(3723)), "1:02:03");
        assert_eq!(bytes(1_449_000_000), "1.4 GB");
        assert_eq!(bytes(999_900), "1.0 MB");
        assert_eq!(bytes(62_000_000_000), "62 GB");
        assert_eq!(percent(0.999), "99%");
    }
}
