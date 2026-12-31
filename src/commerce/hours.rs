//! Hours: when something can be booked, as its merchant writes it once for every week. Stor
//! makes the times of the coming days from it, and each is sold like a place on a map: it
//! has a name of its own (`2027-01-15 14:00`), so one that is sold stays sold whatever the
//! cell says later. Times are by the clock of the place, summer time included.
use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;

/// Furthest ahead times are made, in days, and most of them for one product.
const AHEAD_MAX: u64 = 365;
const TIMES_MAX: usize = super::catalog::PLACES_MAX;
const DAY: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

#[derive(Clone, Debug, PartialEq)]
pub struct Hours {
    /// The open stretches of each day of the week, from Monday, in minutes from midnight.
    week: [Vec<(u32, u32)>; 7],
    pub zone: Tz,
    /// How long one booking takes, in minutes.
    pub minutes: u32,
    /// How many days ahead can be booked, today included.
    ahead: u64,
    /// The least time between booking and beginning, in minutes.
    notice: i64,
    closed: Vec<NaiveDate>,
    /// It is booked by the night: each stretch is the hour of arrival, and of leaving the next
    /// morning.
    by_night: bool,
}
/// A time that can be booked.
#[derive(Clone, Debug, PartialEq)]
pub struct Time {
    /// `2027-01-15 14:00`, by the clock there. A night is its day of arrival: `2027-01-15`.
    pub name: String,
    /// When it can no longer be booked (Unix seconds).
    pub until: i64,
}

/// `10:00`, as minutes from midnight. `24:00` is the end of the day.
fn clock(text: &str) -> anyhow::Result<u32> {
    let wrong = || anyhow::anyhow!("Hours: {text} is not a time like 10:00");
    let (hour, minute) = text.split_once(':').ok_or_else(wrong)?;
    let number = |s: &str| {
        (s.len() <= 2 && !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    match (number(hour), number(minute)) {
        (Some(24), Some(0)) => Ok(24 * 60),
        (Some(hour), Some(minute)) if hour < 24 && minute < 60 => Ok(hour * 60 + minute),
        _ => Err(wrong()),
    }
}
/// Minutes from midnight as a clock shows them.
fn written(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}
/// `45 min`, `2 hours`, `1 day`, as minutes.
fn span(name: &str, text: &str) -> anyhow::Result<u32> {
    let wrong = || anyhow::anyhow!("Hours: {name} must be like 45 min, 2 hours or 1 day");
    let (count, unit) = text.split_once(char::is_whitespace).ok_or_else(wrong)?;
    let count: u32 = count.parse().map_err(|_| wrong())?;
    let each = match unit.trim().to_ascii_lowercase().trim_end_matches('s') {
        "min" | "minute" => 1,
        "hour" => 60,
        "day" => 24 * 60,
        _ => return Err(wrong()),
    };
    count
        .checked_mul(each)
        .filter(|n| *n <= AHEAD_MAX as u32 * 24 * 60)
        .ok_or_else(wrong)
}
/// The days of the week a line is about: `Mon`, `Mon-Fri`, `Sat, Sun`, `Daily`.
fn days(text: &str) -> Option<Vec<usize>> {
    let one = |name: &str| {
        let name = name.trim().to_ascii_lowercase();
        (name.len() >= 3)
            .then(|| DAY.iter().position(|day| name.starts_with(day)))
            .flatten()
    };
    if text.eq_ignore_ascii_case("daily") {
        return Some((0..7).collect());
    }
    let mut found = Vec::new();
    for part in text.split(',') {
        if let Some((from, to)) = part.split_once('-') {
            let (from, to) = (one(from)?, one(to)?);
            // Over the end of the week: Sat-Mon.
            found.extend((0..=(to + 7 - from) % 7).map(|step| (from + step) % 7));
        } else {
            found.push(one(part)?);
        }
    }
    Some(found)
}

impl Hours {
    /// An Hours cell, a line for each thing: `Mon-Fri: 10:00-18:00`, and optionally
    /// `Length`, `Zone`, `Ahead`, `Notice` and `Closed`.
    pub fn parse(cell: &str) -> anyhow::Result<Self> {
        let mut hours = Self {
            week: Default::default(),
            zone: Tz::UTC,
            minutes: 60,
            ahead: 30,
            notice: 0,
            closed: Vec::new(),
            by_night: false,
        };
        for line in cell.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (name, value) = line
                .split_once(':')
                .map(|(name, value)| (name.trim(), value.trim()))
                .filter(|(_, value)| !value.is_empty())
                .ok_or_else(|| {
                    anyhow::anyhow!("Hours: write every line like Mon-Fri: 10:00-18:00")
                })?;
            match name.to_ascii_lowercase().as_str() {
                "length" if value.eq_ignore_ascii_case("1 night") => {
                    (hours.by_night, hours.minutes) = (true, 24 * 60);
                }
                "length" => {
                    hours.minutes = span("Length", value)?;
                    anyhow::ensure!(
                        (5..=24 * 60).contains(&hours.minutes),
                        "Hours: Length is from 5 min to 1 day"
                    );
                }
                "notice" => hours.notice = i64::from(span("Notice", value)?),
                "ahead" => {
                    hours.ahead = u64::from(span("Ahead", value)?).div_ceil(24 * 60);
                }
                "zone" => {
                    hours.zone = value.parse().map_err(|_| {
                        anyhow::anyhow!("Hours: Zone must be a name like Europe/Berlin")
                    })?;
                }
                "closed" => {
                    for day in value.split(',').map(str::trim).filter(|d| !d.is_empty()) {
                        hours.closed.push(day.parse().map_err(|_| {
                            anyhow::anyhow!("Hours: {day} in Closed is not a date like 2026-12-31")
                        })?);
                    }
                }
                _ => {
                    let days = days(name).ok_or_else(|| {
                        anyhow::anyhow!(
                            "Hours: {name} is not a day (Mon, Mon-Fri, Daily), Length, Zone, Ahead, Notice or Closed"
                        )
                    })?;
                    for stretch in value.split(',') {
                        let (from, to) = stretch
                            .split_once('-')
                            .ok_or_else(|| {
                                anyhow::anyhow!("Hours: write when it is open like 10:00-18:00")
                            })
                            .and_then(|(from, to)| Ok((clock(from.trim())?, clock(to.trim())?)))?;
                        for day in &days {
                            hours.week[*day].push((from, to));
                        }
                    }
                }
            }
        }
        for day in &mut hours.week {
            if hours.by_night {
                continue;
            }
            for (from, to) in day.iter() {
                anyhow::ensure!(
                    from < to,
                    "Hours: {}-{} ends before it begins",
                    written(*from),
                    written(*to)
                );
            }
            day.sort_unstable();
            anyhow::ensure!(
                day.windows(2).all(|two| two[0].1 <= two[1].0),
                "Hours: two times of one day overlap"
            );
        }
        anyhow::ensure!(
            hours.week.iter().any(|day| !day.is_empty()),
            "Hours: say when it is open, like Mon-Fri: 10:00-18:00"
        );
        if hours.by_night {
            let mut open = hours.week.iter().flatten();
            let (first, one) = (open.next(), hours.week.iter().all(|day| day.len() < 2));
            anyhow::ensure!(
                one && open.all(|stretch| Some(stretch) == first)
                    && first.is_some_and(|(from, to)| to <= from),
                "Hours: by the night, write the hours of arrival and of leaving once for all days, like Daily: 15:00-11:00"
            );
        }
        Ok(hours)
    }
    /// Booked by the night: the hours of arrival and of leaving.
    pub fn nights(&self) -> Option<(String, String)> {
        let (from, to) = self.week.iter().flatten().next()?;
        self.by_night.then(|| (written(*from), written(*to)))
    }
    /// When the bookings of a stretch begin, in minutes from midnight.
    fn starts(&self, (from, to): (u32, u32)) -> Vec<u32> {
        if self.by_night {
            return vec![from];
        }
        (from..to)
            .step_by(self.minutes as usize)
            .filter(|start| start + self.minutes <= to)
            .collect()
    }
    /// The times that can still be booked at `now`, the nearest first.
    pub fn times(&self, now: i64) -> anyhow::Result<Vec<Time>> {
        let now = DateTime::<Utc>::from_timestamp(now, 0)
            .ok_or_else(|| anyhow::anyhow!("Hours: no such time"))?;
        let today = now.with_timezone(&self.zone).date_naive();
        let mut times = Vec::new();
        for day in (0..self.ahead).filter_map(|n| today.checked_add_days(Days::new(n))) {
            if self.closed.contains(&day) {
                continue;
            }
            for stretch in &self.week[day.weekday().num_days_from_monday() as usize] {
                for start in self.starts(*stretch) {
                    let clock = day.and_time(NaiveTime::MIN) + TimeDelta::minutes(start.into());
                    // An hour the clock skips in spring isn't there to be booked. One it
                    // repeats in autumn is its first.
                    let Some(begins) = self.zone.from_local_datetime(&clock).earliest() else {
                        continue;
                    };
                    let until = begins.timestamp() - self.notice * 60;
                    if until > now.timestamp() {
                        times.push(Time {
                            name: clock
                                .format(if self.by_night {
                                    "%Y-%m-%d"
                                } else {
                                    "%Y-%m-%d %H:%M"
                                })
                                .to_string(),
                            until,
                        });
                    }
                }
            }
        }
        anyhow::ensure!(
            !times.is_empty(),
            "Hours: nothing is open in the days ahead"
        );
        anyhow::ensure!(
            times.len() <= TIMES_MAX,
            "Hours: more than {TIMES_MAX} times to book. Write a longer Length or a shorter Ahead"
        );
        Ok(times)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Thursday, 2026-01-01T00:00:00Z.
    const NEW_YEAR: i64 = 1_767_225_600;
    fn names(cell: &str, now: i64) -> Vec<String> {
        let times = Hours::parse(cell).unwrap().times(now).unwrap();
        times.into_iter().map(|t| t.name).collect()
    }
    #[test]
    fn a_week_becomes_the_times_of_the_days_ahead() {
        let cell =
            "Mon-Fri: 10:00-12:00, 14:00-15:30\nSat: 9:00-10:00\nAhead: 4 days\nClosed: 2026-01-02";
        assert_eq!(
            names(cell, NEW_YEAR),
            [
                "2026-01-01 10:00",
                "2026-01-01 11:00",
                // Half an hour is left over, and isn't sold.
                "2026-01-01 14:00",
                "2026-01-03 09:00",
            ]
        );
        // What has begun, or begins sooner than the notice, is gone.
        let later = NEW_YEAR + 10 * 3600;
        assert_eq!(names(cell, later)[0], "2026-01-01 11:00");
        assert_eq!(
            names(&format!("{cell}\nNotice: 2 hours"), later)[0],
            "2026-01-01 14:00"
        );
        // A week is written over its end too, and a day may be as long as it is.
        let round = Hours::parse("Sat-Mon: 0:00-24:00\nLength: 1 day").unwrap();
        assert_eq!(round.times(NEW_YEAR).unwrap()[0].name, "2026-01-03 00:00");
        assert_eq!(round.times(NEW_YEAR).unwrap()[2].name, "2026-01-05 00:00");
    }
    #[test]
    fn a_night_is_named_by_the_day_of_arrival() {
        let cell = "Daily: 15:00-11:00\nLength: 1 night\nAhead: 3 days\nClosed: 2026-01-02";
        let hours = Hours::parse(cell).unwrap();
        assert_eq!(hours.nights(), Some(("15:00".into(), "11:00".into())));
        // Tonight can be booked until the hour of arrival.
        let times = hours.times(NEW_YEAR).unwrap();
        assert_eq!(times[0].until, NEW_YEAR + 15 * 3600);
        assert_eq!(names(cell, NEW_YEAR), ["2026-01-01", "2026-01-03"]);
        assert_eq!(names(cell, NEW_YEAR + 16 * 3600), ["2026-01-03"]);
        for wrong in [
            "Daily: 11:00-15:00",
            "Mon: 15:00-11:00\nTue: 16:00-11:00",
            "Mon: 15:00-11:00, 16:00-10:00",
        ] {
            let error = Hours::parse(&format!("{wrong}\nLength: 1 night")).unwrap_err();
            assert!(error.to_string().contains("arrival"), "{wrong}: {error}");
        }
        assert_eq!(Hours::parse("Mon: 9:00-10:00").unwrap().nights(), None);
    }
    #[test]
    fn times_are_by_the_clock_there() {
        let berlin = Hours::parse("Daily: 10:00-11:00\nZone: Europe/Berlin").unwrap();
        // Ten in Berlin is nine in winter, and eight in summer.
        assert_eq!(
            berlin.times(NEW_YEAR).unwrap()[0].until,
            NEW_YEAR + 9 * 3600
        );
        let july = 1_782_864_000;
        assert_eq!(berlin.times(july).unwrap()[0].until, july + 8 * 3600);
        // On 2026-03-29 the clock goes from 2:00 to 3:00.
        let night = "Daily: 1:00-4:00\nZone: Europe/Berlin\nAhead: 1 day";
        assert_eq!(
            names(night, 1_774_738_800),
            ["2026-03-29 01:00", "2026-03-29 03:00"]
        );
    }
    #[test]
    fn what_cant_be_read_says_what_to_write() {
        for (cell, expected) in [
            ("", "say when it is open"),
            ("Length: 1 hour", "say when it is open"),
            ("Mon", "write every line like"),
            ("Moonday: 10:00-11:00", "is not a day"),
            ("Mon: 10:00", "like 10:00-18:00"),
            ("Mon: 10:00-25:00", "25:00 is not a time"),
            ("Mon: 12:00-11:00", "ends before it begins"),
            ("Mon: 10:00-12:00, 11:00-13:00", "overlap"),
            ("Mon: 10:00-12:00\nLength: soon", "Length must be like"),
            ("Mon: 10:00-12:00\nLength: 1 min", "from 5 min"),
            ("Mon: 10:00-12:00\nZone: Berlin", "Europe/Berlin"),
            ("Mon: 10:00-12:00\nClosed: Xmas", "Xmas in Closed"),
        ] {
            let error = Hours::parse(cell).unwrap_err().to_string();
            assert!(error.contains(expected), "{cell}: {error}");
        }
        let never = Hours::parse("Fri: 10:00-11:00\nAhead: 1 day").unwrap();
        assert!(never.times(NEW_YEAR).is_err());
        let many = Hours::parse("Daily: 0:00-24:00\nLength: 5 min\nAhead: 365 days").unwrap();
        assert!(
            many.times(NEW_YEAR)
                .unwrap_err()
                .to_string()
                .contains("longer Length")
        );
    }
}
