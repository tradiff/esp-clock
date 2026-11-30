//! US Mountain POSIX timezone resolution, independent of libc and wall-clock corrections.
use chrono::{Datelike, Duration, NaiveDate, Timelike};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub date: NaiveDate,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub utc_offset_seconds: i32,
}

fn nth_sunday(year: i32, month: u32, nth: u32) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let offset = (7 - first.weekday().num_days_from_sunday()) % 7;
    first.checked_add_signed(Duration::days(i64::from(offset + 7 * (nth - 1))))
}

fn at_utc(date: NaiveDate, hour: u32, minute: u32) -> Option<i64> {
    Some(date.and_hms_opt(hour, minute, 0)?.and_utc().timestamp())
}

#[derive(Clone, Copy)]
struct YearTransitions {
    year: i32,
    spring_date: NaiveDate,
    spring: i64,
    fall: i64,
}

impl YearTransitions {
    fn for_year(year: i32) -> Option<Self> {
        let spring_date = nth_sunday(year, 3, 2)?;
        let spring = at_utc(spring_date, 9, 0)?;
        let fall = at_utc(nth_sunday(year, 11, 1)?, 8, 0)?;
        Some(Self {
            year,
            spring_date,
            spring,
            fall,
        })
    }

    fn mountain_from_utc(self, timestamp: i64) -> Option<LocalTime> {
        let utc = chrono::DateTime::from_timestamp(timestamp, 0)?;
        let offset = if timestamp >= self.spring && timestamp < self.fall {
            -6 * 3600
        } else {
            -7 * 3600
        };
        let local = utc.checked_add_signed(Duration::seconds(i64::from(offset)))?;
        Some(LocalTime {
            date: local.date_naive(),
            hour: local.hour() as u8,
            minute: local.minute() as u8,
            second: local.second() as u8,
            utc_offset_seconds: offset,
        })
    }
}

pub fn mountain_from_utc(timestamp: i64) -> Option<LocalTime> {
    let utc = chrono::DateTime::from_timestamp(timestamp, 0)?;
    YearTransitions::for_year(utc.year())?.mountain_from_utc(timestamp)
}

fn rule_occurrences_with(
    date: NaiveDate,
    minute: u16,
    year_cache: &mut Option<YearTransitions>,
) -> Option<[Option<i64>; 2]> {
    if minute >= 1440 {
        return None;
    }
    let naive = at_utc(date, u32::from(minute / 60), u32::from(minute % 60))?;
    let mut found = [None; 2];
    let mut count = 0;
    for offset in [6 * 3600, 7 * 3600] {
        let candidate = naive.checked_add(offset)?;
        let utc_year = chrono::DateTime::from_timestamp(candidate, 0)?.year();
        let transitions = match *year_cache {
            Some(cached) if cached.year == utc_year => cached,
            _ => {
                let computed = YearTransitions::for_year(utc_year)?;
                *year_cache = Some(computed);
                computed
            }
        };
        let local = transitions.mountain_from_utc(candidate)?;
        if local.date == date && u16::from(local.hour) * 60 + u16::from(local.minute) == minute {
            found[count] = Some(candidate);
            count += 1;
        }
    }
    if count == 0 && (120..180).contains(&minute) {
        let transitions = match *year_cache {
            Some(cached) if cached.year == date.year() => cached,
            _ => {
                let computed = YearTransitions::for_year(date.year())?;
                *year_cache = Some(computed);
                computed
            }
        };
        if date == transitions.spring_date {
            found[0] = Some(transitions.spring);
            count = 1;
        }
    }
    if count == 2 && found[0] > found[1] {
        found.swap(0, 1);
    }
    Some(found)
}

/// All real UTC occurrences of a local rule, or the first instant after a spring gap.
pub fn mountain_rule_occurrences(date: NaiveDate, minute: u16) -> Option<Vec<i64>> {
    let mut cache = None;
    let found = rule_occurrences_with(date, minute, &mut cache)?;
    Some(found.into_iter().flatten().collect())
}

/// Next strictly future rule boundary, including both repeated-hour occurrences.
pub fn next_mountain_boundary(rules: &[crate::config::ScheduleRule], now: i64) -> Option<i64> {
    if rules.is_empty() {
        return None;
    }
    let date = mountain_from_utc(now)?.date;
    let mut year_cache = None;
    let mut next = None;
    for days in -1..=2 {
        let day = date.checked_add_signed(Duration::days(days))?;
        for rule in rules {
            for instant in rule_occurrences_with(day, rule.start_minute, &mut year_cache)?
                .into_iter()
                .flatten()
            {
                if instant > now && next.is_none_or(|old| instant < old) {
                    next = Some(instant);
                }
            }
        }
    }
    next
}
