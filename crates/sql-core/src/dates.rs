//! Dates in results: read from text as days since 1970-01-01, and the calendar periods a chart groups them by.

/// A calendar period, in the time the rows show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Period {
    Hour,
    Day,
    /// From Monday, numbered as ISO 8601 does.
    Week,
    Month,
    Quarter,
    Year,
}

/// Half a millisecond in days: a moment read as a fraction of a day may fall this short of the hour it names.
const SLACK: f64 = 0.5e-3 / 86_400.0;

impl Period {
    pub const ALL: [Period; 6] = [Period::Hour, Period::Day, Period::Week, Period::Month, Period::Quarter, Period::Year];

    pub fn label(self) -> &'static str {
        match self {
            Period::Hour => "Hour",
            Period::Day => "Day",
            Period::Week => "Week",
            Period::Month => "Month",
            Period::Quarter => "Quarter",
            Period::Year => "Year",
        }
    }

    /// The number of the period holding `at` (days since 1970-01-01, its offset added); the next one's is one more.
    pub fn of(self, at: f64) -> i64 {
        let at = at + SLACK;
        let day = at.floor() as i64;
        let (year, month, _) = civil(day);
        match self {
            Period::Hour => (at * 24.0).floor() as i64,
            Period::Day => day,
            // 1970-01-01 was a Thursday.
            Period::Week => (day + 3).div_euclid(7),
            Period::Month => year * 12 + month - 1,
            Period::Quarter => year * 4 + (month - 1) / 3,
            Period::Year => year,
        }
    }

    /// When period `n` starts, in days since 1970-01-01.
    pub fn start(self, n: i64) -> f64 {
        match self {
            Period::Hour => n as f64 / 24.0,
            Period::Day => n as f64,
            Period::Week => (n * 7 - 3) as f64,
            Period::Month => days(n.div_euclid(12), n.rem_euclid(12) + 1, 1) as f64,
            Period::Quarter => days(n.div_euclid(4), n.rem_euclid(4) * 3 + 1, 1) as f64,
            Period::Year => days(n, 1, 1) as f64,
        }
    }

    /// Period `n`'s name: `2026-03-01 08:00`, `2026-03-01`, `2026-W09`, `2026-03`, `2026 Q1`, `2026`.
    pub fn name(self, n: i64) -> String {
        let (y, m, d) = civil(self.start(n).floor() as i64);
        match self {
            Period::Hour => {
                let (y, m, d) = civil(n.div_euclid(24));
                format!("{y:04}-{m:02}-{d:02} {:02}:00", n.rem_euclid(24))
            }
            Period::Day => format!("{y:04}-{m:02}-{d:02}"),
            Period::Week => {
                // The year of the week's Thursday.
                let thursday = n * 7;
                let (year, ..) = civil(thursday);
                format!("{year:04}-W{:02}", (thursday - days(year, 1, 1)) / 7 + 1)
            }
            Period::Month => format!("{y:04}-{m:02}"),
            Period::Quarter => format!("{y:04} Q{}", (m - 1) / 3 + 1),
            Period::Year => format!("{y:04}"),
        }
    }
}

/// Days since 1970-01-01 in UTC of `YYYY-MM-DD`, with an optional `[T ]HH:MM[:SS[.fff]]` as a fraction of the day
/// and a UTC offset after it (`Z`, `±HH`, `±HH:MM`, `±HHMM`, `±HH:MM:SS`, as PostgreSQL's `timestamptz` and DuckDB's
/// `TIMESTAMPTZ` print).
pub fn date(text: &str) -> Option<f64> { local(text).map(|(at, _)| at) }

/// A date in UTC, in days since 1970-01-01, and its UTC offset in days (0 without one). Seconds are summed before
/// the one division, so one instant written with two offsets is one value.
pub(crate) fn local(text: &str) -> Option<(f64, f64)> {
    let b = text.as_bytes();
    if b.len() < 10 || !b[..10].is_ascii() || b[4] != b'-' || b[7] != b'-' { return None; }
    let num = |s: &str| s.parse::<i64>().ok().filter(|_| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()));
    let (y, m, d) = (num(text.get(0..4)?)?, num(text.get(5..7)?)?, num(text.get(8..10)?)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None; }
    let rest = text.get(10..)?;
    let (time, offset) = if rest.is_empty() { (0.0, 0.0) } else {
        let rest = rest.strip_prefix(['T', ' '])?;
        let (clock, zone) = match rest.find(['Z', '+', '-']) {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        let mut parts = clock.split(':');
        let h = num(parts.next()?)? as f64;
        let min = num(parts.next()?)? as f64;
        let s = match parts.next() {
            None => 0.0,
            Some(s) if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit() || c == b'.') => s.parse::<f64>().ok()?,
            Some(_) => return None,
        };
        if parts.next().is_some() { return None; }
        let offset = match zone.as_bytes().first() {
            None => 0.0,
            Some(b'Z') if zone.len() == 1 => 0.0,
            Some(sign @ (b'+' | b'-')) => {
                let digits = zone.get(1..)?;
                let fields: Vec<&str> = if digits.contains(':') { digits.split(':').collect() }
                    else if digits.len() == 4 { vec![digits.get(0..2)?, digits.get(2..4)?] } else { vec![digits] };
                if fields.len() > 3 || fields.iter().any(|f| f.len() != 2) { return None; }
                let seconds = fields.iter().zip([3600.0, 60.0, 1.0]).map(|(f, unit)| num(f).map(|n| n as f64 * unit)).sum::<Option<f64>>()?;
                if *sign == b'-' { -seconds } else { seconds }
            }
            Some(_) => return None,
        };
        (h * 3600.0 + min * 60.0 + s, offset)
    };
    Some(((days(y, m, d) as f64 * 86_400.0 + time - offset) / 86_400.0, offset / 86_400.0))
}

/// Days from 1970-01-01 to a civil date (H. Hinnant's algorithm).
pub(crate) fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The civil date of a day count since 1970-01-01.
pub(crate) fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text`'s period by name, in the time it shows.
    fn name(period: Period, text: &str) -> String {
        let (at, offset) = local(text).unwrap();
        period.name(period.of(at + offset))
    }

    #[test]
    fn periods_hold_their_moments() {
        for (text, hour, day, week, month, quarter, year) in [
            ("2026-03-31 23:59:59", "2026-03-31 23:00", "2026-03-31", "2026-W14", "2026-03", "2026 Q1", "2026"),
            ("2026-04-01 00:00", "2026-04-01 00:00", "2026-04-01", "2026-W14", "2026-04", "2026 Q2", "2026"),
            // A leap day, and years whose first and last days are in another year's weeks.
            ("2024-02-29T12:30:00Z", "2024-02-29 12:00", "2024-02-29", "2024-W09", "2024-02", "2024 Q1", "2024"),
            ("2027-01-01", "2027-01-01 00:00", "2027-01-01", "2026-W53", "2027-01", "2027 Q1", "2027"),
            ("2024-12-30", "2024-12-30 00:00", "2024-12-30", "2025-W01", "2024-12", "2024 Q4", "2024"),
            ("1969-12-31 23:00", "1969-12-31 23:00", "1969-12-31", "1970-W01", "1969-12", "1969 Q4", "1969"),
            // The time the row shows, not UTC's.
            ("2026-03-01 00:30:00+02", "2026-03-01 00:00", "2026-03-01", "2026-W09", "2026-03", "2026 Q1", "2026"),
            ("2026-12-31 23:30:00-05:00", "2026-12-31 23:00", "2026-12-31", "2026-W53", "2026-12", "2026 Q4", "2026"),
        ] {
            for (period, expected) in Period::ALL.into_iter().zip([hour, day, week, month, quarter, year]) {
                assert_eq!(name(period, text), expected, "{} of {text}", period.label());
            }
        }
    }

    #[test]
    fn every_hour_of_a_year_is_in_its_own_period() {
        for h in 0..366 * 24 {
            let text = { let (y, m, d) = civil(days(2024, 1, 1) + h / 24); format!("{y:04}-{m:02}-{d:02} {:02}:00:00", h % 24) };
            assert_eq!(name(Period::Hour, &text), &text[..16]);
        }
    }

    #[test]
    fn a_period_starts_in_itself_and_ends_the_one_before() {
        for period in Period::ALL {
            for n in [-500_000, -13, -1, 0, 1, 2023, 24_311, 490_000].into_iter().filter(|n| period == Period::Hour || i64::abs(*n) < 50_000) {
                let start = period.start(n);
                assert_eq!(period.of(start), n, "{} {n}", period.label());
                assert_eq!(period.of(start - 1.0 / 1440.0), n - 1, "{} {n}", period.label());
            }
        }
    }
}
