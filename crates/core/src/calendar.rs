//! Dates, their Czech names and the layout of tasks in a day.

use jiff::ToSpan;
use jiff::civil::{Date, Time};

pub const DAY_MINUTES: u32 = 24 * 60;
/// Dragging in the week moves by this many minutes.
pub const STEP: u32 = 15;

const MONTHS: [&str; 12] = [
    "leden",
    "únor",
    "březen",
    "duben",
    "květen",
    "červen",
    "červenec",
    "srpen",
    "září",
    "říjen",
    "listopad",
    "prosinec",
];
pub const WEEKDAYS: [&str; 7] = ["po", "út", "st", "čt", "pá", "so", "ne"];

pub fn add_days(date: Date, days: i32) -> Date {
    date.saturating_add(days.days())
}

pub fn monday(date: Date) -> Date {
    add_days(date, -i32::from(date.weekday().to_monday_zero_offset()))
}

/// Days of all weeks that touch the month.
pub fn month_days(date: Date) -> Vec<Date> {
    let start = monday(date.first_of_month());
    let end = add_days(monday(date.last_of_month()), 7);
    let mut days = Vec::with_capacity(42);
    let mut day = start;
    while day < end && days.len() < 42 {
        days.push(day);
        day = add_days(day, 1);
    }
    days
}

pub fn add_months(date: Date, months: i32) -> Date {
    date.first_of_month().saturating_add(months.months())
}

pub fn month_title(date: Date) -> String {
    format!("{} {}", MONTHS[date.month() as usize - 1], date.year())
}

/// `28. 12. – 3. 1. 2027`
pub fn week_title(date: Date) -> String {
    let (from, to) = (monday(date), add_days(monday(date), 6));
    let year = if from.year() == to.year() {
        String::new()
    } else {
        format!(" {}", from.year())
    };
    format!(
        "{}. {}.{year} – {}. {}. {}",
        from.day(),
        from.month(),
        to.day(),
        to.month(),
        to.year()
    )
}

/// The year only when it is not the current one.
pub fn short_date(date: Date, today: Date) -> String {
    if date.year() == today.year() {
        format!("{}. {}.", date.day(), date.month())
    } else {
        format!("{}. {}. {}", date.day(), date.month(), date.year())
    }
}

/// Understands `2026-12-29`, `29. 12.` and `29.12.2026`.
pub fn parse_date(text: &str, today: Date) -> Option<Date> {
    let text = text.trim();
    if text.len() == 10
        && let Ok(date) = text.parse()
    {
        return Some(date);
    }
    let parts: Vec<&str> = text
        .trim_end_matches('.')
        .split('.')
        .map(str::trim)
        .collect();
    let (day, month, year) = match parts.as_slice() {
        [day, month] => (day, month, today.year()),
        [day, month, year] if year.len() == 4 => (day, month, year.parse().ok()?),
        _ => return None,
    };
    Date::new(year, month.parse().ok()?, day.parse().ok()?).ok()
}

/// Understands `9`, `9:30` and `9.30`.
pub fn parse_time(text: &str) -> Option<Time> {
    let text = text.trim();
    let (hour, minute) = text.split_once([':', '.']).unwrap_or((text, "0"));
    if hour.is_empty() || minute.is_empty() || minute.len() > 2 {
        return None;
    }
    Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
}

pub fn minutes(time: Time) -> u32 {
    time.hour() as u32 * 60 + time.minute() as u32
}

/// Minutes from midnight rounded to the step, always inside of the day.
pub fn snap(minutes: f32) -> u32 {
    let steps = (minutes / STEP as f32).round().max(0.) as u32;
    (steps * STEP).min(DAY_MINUTES - STEP)
}

pub fn time_of(minutes: u32) -> Time {
    let minutes = minutes.min(DAY_MINUTES - 1);
    Time::constant((minutes / 60) as i8, (minutes % 60) as i8, 0, 0)
}

/// Places overlapping intervals side by side. Returns the column of each one
/// and the number of columns its group needs. Expects them sorted by start.
pub fn lanes(intervals: &[(u32, u32)]) -> Vec<(usize, usize)> {
    let mut result = vec![(0, 1); intervals.len()];
    let mut group = 0;
    let mut ends: Vec<u32> = Vec::new();
    for (ix, (start, end)) in intervals.iter().enumerate() {
        if ends.iter().all(|end| end <= start) {
            let count = ends.len().max(1);
            result[group..ix].iter_mut().for_each(|r| r.1 = count);
            group = ix;
            ends.clear();
        }
        let lane = ends.iter().position(|end| end <= start);
        let lane = lane.unwrap_or_else(|| {
            ends.push(0);
            ends.len() - 1
        });
        ends[lane] = *end;
        result[ix].0 = lane;
    }
    let count = ends.len().max(1);
    result[group..].iter_mut().for_each(|r| r.1 = count);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn weeks_start_on_monday() {
        assert_eq!(monday(date(2026, 12, 29)), date(2026, 12, 28));
        assert_eq!(monday(date(2027, 1, 3)), date(2026, 12, 28));
        let days = month_days(date(2026, 11, 15));
        assert_eq!(days.first(), Some(&date(2026, 10, 26)));
        assert_eq!(days.last(), Some(&date(2026, 12, 6)));
        assert_eq!(month_days(date(2027, 2, 1)).len(), 28);
        assert_eq!(add_months(date(2026, 12, 31), 2), date(2027, 2, 1));
        assert_eq!(week_title(date(2026, 12, 29)), "28. 12. 2026 – 3. 1. 2027");
        assert_eq!(month_title(date(2026, 9, 1)), "září 2026");
    }

    #[test]
    fn typed_dates_and_times() {
        let today = date(2026, 12, 29);
        assert_eq!(parse_date("2027-01-02", today), Some(date(2027, 1, 2)));
        assert_eq!(parse_date("2. 1.", today), Some(date(2026, 1, 2)));
        assert_eq!(parse_date("2.1.2027", today), Some(date(2027, 1, 2)));
        assert_eq!(parse_date("31. 2.", today), None);
        assert_eq!(parse_date("zítra", today), None);
        assert_eq!(parse_time("9"), Some(Time::constant(9, 0, 0, 0)));
        assert_eq!(parse_time("14:05"), Some(Time::constant(14, 5, 0, 0)));
        assert_eq!(parse_time("25:00"), None);
        assert_eq!(snap(-20.), 0);
        assert_eq!(snap(68.), 75);
        assert_eq!(snap(5000.), 1425);
    }

    #[test]
    fn overlapping_tasks_are_side_by_side() {
        assert_eq!(lanes(&[(0, 60), (60, 120)]), [(0, 1), (0, 1)]);
        assert_eq!(
            lanes(&[(0, 60), (30, 90), (60, 120), (200, 210)]),
            [(0, 2), (1, 2), (0, 2), (0, 1)]
        );
        assert_eq!(lanes(&[]), []);
    }
}
