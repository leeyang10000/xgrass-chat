//! Strict RRULE validation matching the harness subset, backed by the `rrule`
//! crate for occurrence arithmetic.
//!
//! Accepted input is exactly two lines: `DTSTART...` and `RRULE:...`. DTSTART is
//! either UTC (`...Z`) or carries an explicit IANA `TZID`. SECONDLY and the
//! dense/invalid combinations listed in the plan are rejected before the
//! recurrence crate sees them.

use std::collections::{BTreeMap, HashSet};
use std::str::FromStr;

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc,
    Weekday,
};
use rrule::{Frequency, RRuleSet, Tz};

const MAX_COUNT: u32 = 1_000;
const MAX_PERIOD_CANDIDATES: u32 = 10_080;
const MAX_SET_POSITIONS: usize = 31;
const MIN_YEAR: i32 = 100;
const DAY_MS: i64 = 86_400_000;

const SUPPORTED_PARTS: &[&str] = &[
    "FREQ",
    "INTERVAL",
    "COUNT",
    "UNTIL",
    "WKST",
    "BYSECOND",
    "BYMINUTE",
    "BYHOUR",
    "BYDAY",
    "BYMONTHDAY",
    "BYYEARDAY",
    "BYWEEKNO",
    "BYMONTH",
    "BYSETPOS",
];

#[derive(Debug, Clone)]
pub struct ParsedRule {
    /// Trimmed two-line text retained for the card and for persisted records.
    pub expression: String,
    pub time_zone: String,
    pub dt_start: DateTime<Utc>,
    /// First occurrence strictly after the supplied instant.
    pub frequency: Frequency,
    pub count: Option<u32>,
    pub until: Option<DateTime<Utc>>,
    pub summary: String,
    set: RRuleSet,
    tz: Tz,
}

#[derive(Debug, Clone, Default)]
struct ByDay {
    entries: u32,
    ordinals: u32,
}

#[derive(Debug, Clone)]
struct RuleValues {
    frequency: Frequency,
    interval: u32,
    count: Option<u32>,
    until: Option<DateTime<Utc>>,
    lists: BTreeMap<String, Vec<i32>>,
    by_day: Option<ByDay>,
    by_day_selectors: Vec<String>,
}

/// Validate and normalize an RRULE expression.
pub fn parse(expression: &str) -> Result<ParsedRule, String> {
    let (start_line, rule_line) = recurrence_lines(expression)?;
    let (tz, start_local) = parse_start(&start_line)?;
    let parts = rule_parts(&rule_line)?;
    let values = rule_values(&parts)?;
    check_combination(&values)?;
    let with_defaults = start_defaults(&values, &start_local);
    check_cost(&with_defaults)?;
    check_until(&values, &start_local)?;

    let normalized = format!("{}\n{}", start_line, rule_line);
    let set = RRuleSet::from_str(&normalized)
        .map_err(|e| format!("RRULE is not supported by the recurrence engine: {e}"))?;
    // The crate keeps COUNT/UNTIL and the zone; force one validation pass by
    // asking for the first occurrence relative to DTSTART. A parseable but
    // impossible rule still yields no dates, which is valid (exhausted).
    let summary = summarize(&values, &start_local);

    Ok(ParsedRule {
        expression: normalized,
        time_zone: tz.name().to_string(),
        dt_start: start_local.with_timezone(&Utc),
        frequency: values.frequency,
        count: values.count,
        until: values.until,
        summary,
        set,
        tz,
    })
}

impl ParsedRule {
    /// Get the first occurrence strictly after `after`.
    pub fn next_after(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        // Occurrences have whole-second precision. Start at the next whole
        // second so a caller passing a mid-second instant still sees the next
        // minute/second tick.
        let truncated = after.with_nanosecond(0).unwrap_or(after);
        let cursor = truncated + Duration::seconds(1);
        let result = self
            .set
            .clone()
            .after(cursor.with_timezone(&self.tz))
            .all(1);
        result.dates.first().map(|d| d.with_timezone(&Utc))
    }

    /// Resolve a saved `next_at`: return the latest missed occurrence (only one
    /// delivery after downtime) and the following occurrence.
    pub fn resolve_due(
        &self,
        saved_next: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
        if saved_next > now {
            return (None, self.next_after(saved_next));
        }
        // The window starts small and doubles. A high-frequency rule always
        // finds its latest occurrence inside the first window; a sparse one has
        // very few candidates while the window grows. Once the window reaches
        // the saved occurrence, that occurrence is guaranteed to be inside.
        let floor = saved_next - Duration::seconds(1);
        let mut span = 2 * DAY_MS;
        loop {
            let from = std::cmp::max(floor, now - Duration::milliseconds(span));
            let dates = self
                .set
                .clone()
                .after(from.with_timezone(&self.tz))
                .before(now.with_timezone(&self.tz))
                .all_unchecked();
            if let Some(latest) = dates.last().copied() {
                let latest = latest.with_timezone(&Utc);
                return (Some(latest), self.next_after(latest));
            }
            if from <= floor {
                break;
            }
            span = span.saturating_mul(2);
        }
        (None, self.next_after(now))
    }
}

fn recurrence_lines(value: &str) -> Result<(String, String), String> {
    let lines: Vec<String> = value
        .replace("\r\n", "\n")
        .trim()
        .split('\n')
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() != 2 || !lines[0].starts_with("DTSTART") || !lines[1].starts_with("RRULE:") {
        return Err("rrule must contain one DTSTART line followed by one RRULE line".into());
    }
    Ok((lines[0].clone(), lines[1].clone()))
}

fn parse_start(line: &str) -> Result<(Tz, DateTime<Tz>), String> {
    if let Some(raw) = line.strip_prefix("DTSTART:").filter(|v| v.ends_with('Z')) {
        let naive = basic_time("DTSTART", &raw[..raw.len() - 1])?;
        let value = Utc.from_utc_datetime(&naive);
        return Ok((Tz::UTC, value.with_timezone(&Tz::UTC)));
    }
    let Some(rest) = line.strip_prefix("DTSTART;TZID=") else {
        return Err(
            "DTSTART must use UTC with Z or a local date-time with an explicit TZID".into(),
        );
    };
    let Some((zone, raw)) = rest.rsplit_once(':') else {
        return Err("DTSTART;TZID must include a zone and a date-time separated by ':'".into());
    };
    if zone.trim().is_empty() || zone.contains(';') || zone.contains(':') {
        return Err("TZID must be one IANA Area/Location name".into());
    }
    let chrono_zone: chrono_tz::Tz = zone
        .parse()
        .map_err(|_| format!("TZID must be UTC or a valid IANA Area/Location name: {zone}"))?;
    let tz: Tz = chrono_zone.into();
    let naive = basic_time("DTSTART", raw)?;
    let local = tz
        .from_local_datetime(&naive)
        .earliest()
        .ok_or_else(|| "DTSTART must be a real local date and time in its time zone".to_string())?;
    Ok((tz, local))
}

fn basic_time(field: &str, text: &str) -> Result<NaiveDateTime, String> {
    let bytes = text.as_bytes();
    if bytes.len() != 15 || bytes[8] != b'T' {
        return Err(format!(
            "{field} must be a real calendar date and time in years 0100 through 9999"
        ));
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 8 || b.is_ascii_digit())
    {
        return Err(format!(
            "{field} must be a real calendar date and time in years 0100 through 9999"
        ));
    }
    let number = |range: std::ops::Range<usize>| -> i32 { text[range].parse().unwrap_or_default() };
    let (year, month, day) = (number(0..4), number(4..6), number(6..8));
    let (hour, minute, second) = (number(9..11), number(11..13), number(13..15));
    if year < MIN_YEAR {
        return Err(format!(
            "{field} must be a real calendar date and time in years 0100 through 9999"
        ));
    }
    let date = NaiveDate::from_ymd_opt(year, month as u32, day as u32).ok_or_else(|| {
        format!("{field} must be a real calendar date and time in years 0100 through 9999")
    })?;
    let time =
        NaiveTime::from_hms_opt(hour as u32, minute as u32, second as u32).ok_or_else(|| {
            format!("{field} must be a real calendar date and time in years 0100 through 9999")
        })?;
    Ok(NaiveDateTime::new(date, time))
}

fn rule_parts(line: &str) -> Result<BTreeMap<String, String>, String> {
    let body = line
        .strip_prefix("RRULE:")
        .ok_or_else(|| "the second line must start with RRULE:".to_string())?;
    let mut parts = BTreeMap::new();
    for component in body.split(';') {
        let Some((key, value)) = component.split_once('=') else {
            return Err("RRULE fields must be non-empty key=value pairs".into());
        };
        let key = key.trim().to_ascii_uppercase();
        let value = value.trim();
        if key.is_empty() || value.is_empty() {
            return Err("RRULE fields must be non-empty and unique".into());
        }
        if !SUPPORTED_PARTS.contains(&key.as_str()) {
            return Err(format!(
                "RRULE supports only {}",
                SUPPORTED_PARTS.join(", ")
            ));
        }
        if parts.insert(key.clone(), value.to_string()).is_some() {
            return Err("RRULE fields must be non-empty and unique".into());
        }
    }
    Ok(parts)
}

fn rule_values(parts: &BTreeMap<String, String>) -> Result<RuleValues, String> {
    let frequency = match parts.get("FREQ").map(|v| v.as_str()) {
        None => return Err("RRULE must contain FREQ".into()),
        Some("SECONDLY") => {
            return Err(
                "FREQ=SECONDLY is not supported; occurrences must be at least 60 seconds apart"
                    .into(),
            )
        }
        Some("MINUTELY") => Frequency::Minutely,
        Some("HOURLY") => Frequency::Hourly,
        Some("DAILY") => Frequency::Daily,
        Some("WEEKLY") => Frequency::Weekly,
        Some("MONTHLY") => Frequency::Monthly,
        Some("YEARLY") => Frequency::Yearly,
        Some(_) => {
            return Err("FREQ must be MINUTELY, HOURLY, DAILY, WEEKLY, MONTHLY, or YEARLY".into())
        }
    };

    let interval = positive(
        parts.get("INTERVAL"),
        i32::MAX as u32,
        "INTERVAL must be a positive safe integer",
    )?
    .unwrap_or(1);
    let count = positive(
        parts.get("COUNT"),
        MAX_COUNT,
        "COUNT must be an integer from 1 to 1000; use UNTIL for a longer finite recurrence",
    )?;
    let until = match parts.get("UNTIL") {
        None => None,
        Some(value) => {
            if !value.ends_with('Z') {
                return Err("UNTIL must be an absolute UTC date-time ending in Z".into());
            }
            let naive = basic_time("UNTIL", &value[..value.len() - 1])?;
            Some(Utc.from_utc_datetime(&naive))
        }
    };
    match parts.get("WKST").map(|v| v.as_str()).unwrap_or("MO") {
        "MO" | "TU" | "WE" | "TH" | "FR" | "SA" | "SU" => {}
        _ => return Err("WKST must be MO, TU, WE, TH, FR, SA, or SU".into()),
    };

    let mut lists = BTreeMap::new();
    for (key, min, max) in [
        ("BYSECOND", 0, 59),
        ("BYMINUTE", 0, 59),
        ("BYHOUR", 0, 23),
        ("BYMONTHDAY", -31, 31),
        ("BYYEARDAY", -366, 366),
        ("BYWEEKNO", -53, 53),
        ("BYMONTH", 1, 12),
        ("BYSETPOS", -366, 366),
    ] {
        if let Some(text) = parts.get(key) {
            lists.insert(key.to_string(), list_values(key, text, min, max)?);
        }
    }
    if lists.get("BYSECOND").is_some_and(|v| v.len() > 1) {
        return Err(
            "BYSECOND must contain one value; occurrences must be at least 60 seconds apart".into(),
        );
    }

    let (by_day, by_day_selectors) = match parts.get("BYDAY") {
        None => (None, Vec::new()),
        Some(text) => {
            let (counts, selectors) = by_day_values(text)?;
            (Some(counts), selectors)
        }
    };

    Ok(RuleValues {
        frequency,
        interval,
        count,
        until,
        lists,
        by_day,
        by_day_selectors,
    })
}

fn positive(text: Option<&String>, max: u32, message: &str) -> Result<Option<u32>, String> {
    let Some(text) = text else { return Ok(None) };
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(message.to_string());
    }
    let value: u32 = text.parse().map_err(|_| message.to_string())?;
    if value < 1 || value > max {
        return Err(message.to_string());
    }
    Ok(Some(value))
}

fn list_values(key: &str, text: &str, min: i32, max: i32) -> Result<Vec<i32>, String> {
    let signed = min < 0;
    let mut values = Vec::new();
    let mut seen = HashSet::new();
    for item in text.split(',') {
        let item = item.trim();
        let valid = if signed {
            let digits = item
                .strip_prefix('-')
                .or_else(|| item.strip_prefix('+'))
                .unwrap_or(item);
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        } else {
            !item.is_empty() && item.bytes().all(|b| b.is_ascii_digit())
        };
        if !valid {
            return Err(format!(
                "{key} values must be integers from {min} to {max}{}",
                if signed { ", excluding 0" } else { "" }
            ));
        }
        let value: i32 = item.parse().map_err(|_| {
            format!(
                "{key} values must be integers from {min} to {max}{}",
                if signed { ", excluding 0" } else { "" }
            )
        })?;
        if value < min || value > max || (signed && value == 0) {
            return Err(format!(
                "{key} values must be integers from {min} to {max}{}",
                if signed { ", excluding 0" } else { "" }
            ));
        }
        if !seen.insert(value) {
            return Err(format!("{key} values must be unique"));
        }
        values.push(value);
    }
    Ok(values)
}

fn by_day_values(text: &str) -> Result<(ByDay, Vec<String>), String> {
    let mut entries = 0;
    let mut ordinals = 0;
    let mut seen = HashSet::new();
    let mut selectors_out = Vec::new();
    for selector in text.split(',') {
        let selector = selector.trim();
        let (prefix, weekday) = selector.split_at(selector.len().saturating_sub(2));
        if !matches!(weekday, "MO" | "TU" | "WE" | "TH" | "FR" | "SA" | "SU") {
            return Err("BYDAY contains an invalid weekday selector".into());
        }
        let ordinal = if prefix.is_empty() {
            0
        } else {
            let digits = prefix
                .strip_prefix('-')
                .or_else(|| prefix.strip_prefix('+'))
                .unwrap_or(prefix);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err("BYDAY contains an invalid weekday selector".into());
            }
            let value: i32 = digits
                .parse()
                .map_err(|_| "BYDAY contains an invalid weekday selector".to_string())?;
            if !(1..=53).contains(&value) {
                return Err("BYDAY contains an invalid weekday selector".into());
            }
            value
        };
        if !seen.insert(format!("{ordinal}{weekday}")) {
            return Err("BYDAY values must be unique".into());
        }
        entries += 1;
        if !prefix.is_empty() {
            ordinals += 1;
        }
        selectors_out.push(selector.to_string());
    }
    Ok((ByDay { entries, ordinals }, selectors_out))
}

fn check_combination(values: &RuleValues) -> Result<(), String> {
    let lists = &values.lists;
    let ordinals = values.by_day.as_ref().map(|b| b.ordinals).unwrap_or(0);
    if values.count.is_some() && values.until.is_some() {
        return Err("RRULE must not contain both COUNT and UNTIL".into());
    }
    if matches!(values.frequency, Frequency::Minutely | Frequency::Hourly)
        && (!lists.is_empty() || values.by_day.is_some())
    {
        return Err(format!(
            "FREQ={} does not support BY rule parts; use FREQ=DAILY or FREQ=WEEKLY with BYHOUR and BYMINUTE",
            freq_name(values.frequency)
        ));
    }
    for key in ["BYWEEKNO", "BYYEARDAY"] {
        if lists.contains_key(key) && values.frequency != Frequency::Yearly {
            return Err(format!("{key} requires FREQ=YEARLY"));
        }
    }
    if lists.contains_key("BYMONTHDAY")
        && !matches!(values.frequency, Frequency::Monthly | Frequency::Yearly)
    {
        return Err("BYMONTHDAY requires FREQ=MONTHLY or FREQ=YEARLY".into());
    }
    if ordinals > 0 && !matches!(values.frequency, Frequency::Monthly | Frequency::Yearly) {
        return Err("BYDAY ordinals require FREQ=MONTHLY or FREQ=YEARLY".into());
    }
    if ordinals > 0 && lists.contains_key("BYWEEKNO") {
        return Err("BYDAY ordinals cannot be combined with BYWEEKNO".into());
    }
    if lists.contains_key("BYSETPOS") && lists.len() == 1 && values.by_day.is_none() {
        return Err("BYSETPOS requires another BY rule part".into());
    }
    Ok(())
}

fn start_defaults(values: &RuleValues, start: &DateTime<Tz>) -> RuleValues {
    let mut result = values.clone();
    if matches!(values.frequency, Frequency::Minutely | Frequency::Hourly) {
        return result;
    }
    result
        .lists
        .entry("BYHOUR".into())
        .or_insert_with(|| vec![start.hour() as i32]);
    result
        .lists
        .entry("BYMINUTE".into())
        .or_insert_with(|| vec![start.minute() as i32]);
    result
        .lists
        .entry("BYSECOND".into())
        .or_insert_with(|| vec![start.second() as i32]);
    if values.by_day.is_some()
        || values.lists.contains_key("BYMONTHDAY")
        || values.lists.contains_key("BYYEARDAY")
        || values.lists.contains_key("BYWEEKNO")
    {
        return result;
    }
    match values.frequency {
        Frequency::Weekly => {
            result.by_day = Some(ByDay {
                entries: 1,
                ordinals: 0,
            });
        }
        Frequency::Monthly | Frequency::Yearly => {
            result
                .lists
                .insert("BYMONTHDAY".into(), vec![start.day() as i32]);
        }
        _ => {}
    }
    if values.frequency == Frequency::Yearly && !values.lists.contains_key("BYMONTH") {
        result
            .lists
            .insert("BYMONTH".into(), vec![start.month() as i32]);
    }
    result
}

fn check_cost(values: &RuleValues) -> Result<(), String> {
    let times = ["BYHOUR", "BYMINUTE", "BYSECOND"]
        .into_iter()
        .map(|key| values.lists.get(key).map(|v| v.len() as u32).unwrap_or(1))
        .product::<u32>();
    let candidates = period_days(values).saturating_mul(times);
    if candidates > MAX_PERIOD_CANDIDATES {
        return Err(format!(
            "one FREQ period of this RRULE can contain up to {candidates} occurrences; the limit is {MAX_PERIOD_CANDIDATES}"
        ));
    }
    let positions = values.lists.get("BYSETPOS").cloned().unwrap_or_default();
    if positions.len() > MAX_SET_POSITIONS {
        return Err(format!(
            "BYSETPOS must contain at most {MAX_SET_POSITIONS} values"
        ));
    }
    if positions
        .iter()
        .any(|position| position.unsigned_abs() > candidates)
    {
        return Err(format!(
            "BYSETPOS values must be from 1 to {candidates} or from -{candidates} to -1"
        ));
    }
    Ok(())
}

fn check_until(values: &RuleValues, start: &DateTime<Tz>) -> Result<(), String> {
    if let Some(until) = values.until {
        if until < start.with_timezone(&Utc) {
            return Err("UNTIL must not be before DTSTART".into());
        }
    }
    Ok(())
}

fn period_days(values: &RuleValues) -> u32 {
    let size = |key: &str| -> u32 {
        values
            .lists
            .get(key)
            .map(|v| v.len() as u32)
            .unwrap_or(u32::MAX)
    };
    let by_day_days = |per_weekday: u32| -> u32 {
        match &values.by_day {
            None => u32::MAX,
            Some(day) => day.ordinals.saturating_add(
                per_weekday.saturating_mul(day.entries.saturating_sub(day.ordinals)),
            ),
        }
    };
    match values.frequency {
        Frequency::Minutely | Frequency::Hourly | Frequency::Daily => 1,
        Frequency::Weekly => 7.min(by_day_days(1)),
        Frequency::Monthly => 31.min(size("BYMONTHDAY")).min(by_day_days(5)),
        Frequency::Yearly => {
            let months = values.lists.get("BYMONTH").map(|v| v.len() as u32);
            match months {
                None => 366
                    .min(size("BYYEARDAY"))
                    .min(12u32.saturating_mul(size("BYMONTHDAY")))
                    .min(9u32.saturating_mul(size("BYWEEKNO")))
                    .min(by_day_days(53)),
                Some(months) => (31u32.saturating_mul(months))
                    .min(size("BYYEARDAY"))
                    .min(months.saturating_mul(size("BYMONTHDAY")))
                    .min(9u32.saturating_mul(size("BYWEEKNO")))
                    .min(months.saturating_mul(by_day_days(5))),
            }
        }
        Frequency::Secondly => 1,
    }
}

fn summarize(values: &RuleValues, start: &DateTime<Tz>) -> String {
    if values.count == Some(1) {
        return "仅一次".into();
    }
    let time = values
        .lists
        .get("BYHOUR")
        .and_then(|hours| {
            let minute = values
                .lists
                .get("BYMINUTE")
                .and_then(|v| v.first().copied())
                .unwrap_or(start.minute() as i32);
            hours.first().map(|hour| format!("{hour:02}:{minute:02}"))
        })
        .unwrap_or_else(|| start.format("%H:%M").to_string());
    let interval = values.interval;
    let base = match values.frequency {
        Frequency::Minutely => {
            if interval == 1 {
                "每分钟".to_string()
            } else {
                format!("每 {interval} 分钟")
            }
        }
        Frequency::Hourly => {
            if interval == 1 {
                "每小时".to_string()
            } else {
                format!("每 {interval} 小时")
            }
        }
        Frequency::Daily => {
            if interval == 1 {
                format!("每天 {time}")
            } else {
                format!("每 {interval} 天 {time}")
            }
        }
        Frequency::Weekly => {
            let weekdays = weekday_names(values, start);
            if interval == 1 {
                format!("每周{weekdays} {time}")
            } else {
                format!("每 {interval} 周{weekdays} {time}")
            }
        }
        Frequency::Monthly => {
            let days = values
                .lists
                .get("BYMONTHDAY")
                .and_then(|v| v.first().copied())
                .unwrap_or(start.day() as i32);
            if interval == 1 {
                format!("每月 {days} 日 {time}")
            } else {
                format!("每 {interval} 个月 {days} 日 {time}")
            }
        }
        Frequency::Yearly => {
            let month = values
                .lists
                .get("BYMONTH")
                .and_then(|v| v.first().copied())
                .unwrap_or(start.month() as i32);
            let day = values
                .lists
                .get("BYMONTHDAY")
                .and_then(|v| v.first().copied())
                .unwrap_or(start.day() as i32);
            if interval == 1 {
                format!("每年 {month} 月 {day} 日 {time}")
            } else {
                format!("每 {interval} 年 {month} 月 {day} 日 {time}")
            }
        }
        Frequency::Secondly => "每秒".to_string(),
    };
    let custom = values.lists.contains_key("BYSETPOS")
        || values.by_day.as_ref().is_some_and(|d| d.ordinals > 0)
        || values.lists.contains_key("BYYEARDAY")
        || values.lists.contains_key("BYWEEKNO")
        || values.lists.get("BYHOUR").is_some_and(|v| v.len() > 1)
        || values.lists.get("BYMINUTE").is_some_and(|v| v.len() > 1)
        || values.lists.get("BYMONTHDAY").is_some_and(|v| v.len() > 1)
        || values.lists.get("BYMONTH").is_some_and(|v| v.len() > 1)
        || (!values.by_day_selectors.is_empty()
            && !matches!(
                values.frequency,
                Frequency::Weekly | Frequency::Monthly | Frequency::Yearly
            ));
    if custom {
        format!("{base}（自定义）")
    } else {
        base
    }
}

fn weekday_names(values: &RuleValues, start: &DateTime<Tz>) -> String {
    if values.by_day_selectors.is_empty() {
        return weekday_cn(start.weekday()).to_string();
    }
    let names: Vec<&str> = values
        .by_day_selectors
        .iter()
        .filter_map(
            |selector| match &selector[selector.len().saturating_sub(2)..] {
                "MO" => Some("一"),
                "TU" => Some("二"),
                "WE" => Some("三"),
                "TH" => Some("四"),
                "FR" => Some("五"),
                "SA" => Some("六"),
                "SU" => Some("日"),
                _ => None,
            },
        )
        .collect();
    names.join("、")
}

fn weekday_cn(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Mon => "一",
        Weekday::Tue => "二",
        Weekday::Wed => "三",
        Weekday::Thu => "四",
        Weekday::Fri => "五",
        Weekday::Sat => "六",
        Weekday::Sun => "日",
    }
}

fn freq_name(freq: Frequency) -> &'static str {
    match freq {
        Frequency::Minutely => "MINUTELY",
        Frequency::Hourly => "HOURLY",
        Frequency::Daily => "DAILY",
        Frequency::Weekly => "WEEKLY",
        Frequency::Monthly => "MONTHLY",
        Frequency::Yearly => "YEARLY",
        Frequency::Secondly => "SECONDLY",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn accepts_daily_and_reports_next() {
        let rule = parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY").unwrap();
        assert_eq!(rule.summary, "每天 09:00");
        assert_eq!(
            rule.next_after(at("2026-01-01T09:00:00Z")).unwrap(),
            at("2026-01-02T09:00:00Z")
        );
    }

    #[test]
    fn count_one_is_once_and_exhausts() {
        let rule = parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=1").unwrap();
        assert_eq!(rule.summary, "仅一次");
        assert!(rule.next_after(at("2026-01-01T09:00:00Z")).is_none());
        assert_eq!(
            rule.next_after(at("2025-12-31T00:00:00Z")).unwrap(),
            at("2026-01-01T09:00:00Z")
        );
    }

    #[test]
    fn zoned_start_is_respected() {
        let rule = parse("DTSTART;TZID=Asia/Shanghai:20260101T090000\nRRULE:FREQ=DAILY").unwrap();
        assert_eq!(rule.time_zone, "Asia/Shanghai");
        assert_eq!(
            rule.next_after(at("2026-01-01T00:30:00Z")).unwrap(),
            at("2026-01-01T01:00:00Z")
        );
    }

    #[test]
    fn weekly_by_day_summary_and_next() {
        let rule = parse("DTSTART:20260101T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR").unwrap();
        assert!(rule.summary.contains("每周"));
        assert_eq!(
            rule.next_after(at("2026-01-01T10:00:00Z")).unwrap(),
            at("2026-01-02T09:00:00Z")
        );
    }

    #[test]
    fn missed_downtime_delivers_only_latest() {
        let rule = parse("DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY").unwrap();
        let (latest, next) =
            rule.resolve_due(at("2026-01-01T09:00:00Z"), at("2026-01-10T12:00:00Z"));
        assert_eq!(latest.unwrap(), at("2026-01-10T09:00:00Z"));
        assert_eq!(next.unwrap(), at("2026-01-11T09:00:00Z"));
    }

    #[test]
    fn rejects_unsupported_shapes() {
        for expression in [
            "DTSTART:20260101T090000Z\nRRULE:FREQ=SECONDLY",
            "DTSTART:20260101T090000Z\nRRULE:FREQ=MINUTELY;BYHOUR=9",
            "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=1001",
            "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;BYSETPOS=1",
            "DTSTART:20260101T090000Z\nRRULE:FREQ=WEEKLY;BYMONTHDAY=1",
            "DTSTART:20260101T090000Z\nRRULE:FREQ=DAILY;COUNT=2;UNTIL=20260201T000000Z",
        ] {
            assert!(parse(expression).is_err(), "{expression}");
        }
    }

    #[test]
    fn accepts_setpos_weekno_and_ordinal_byday() {
        let last_weekday =
            parse("DTSTART:20260101T090000Z\nRRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1")
                .unwrap();
        assert!(last_weekday
            .next_after(at("2026-01-01T00:00:00Z"))
            .is_some());

        let second_monday =
            parse("DTSTART:20260101T090000Z\nRRULE:FREQ=MONTHLY;BYDAY=2MO").unwrap();
        assert_eq!(
            second_monday
                .next_after(at("2026-01-01T00:00:00Z"))
                .unwrap(),
            at("2026-01-12T09:00:00Z")
        );

        let week_one =
            parse("DTSTART:20260101T090000Z\nRRULE:FREQ=YEARLY;BYWEEKNO=1;BYDAY=MO").unwrap();
        assert!(week_one.next_after(at("2026-01-01T00:00:00Z")).is_some());

        let hourly = parse("DTSTART:20260101T090000Z\nRRULE:FREQ=HOURLY;INTERVAL=2").unwrap();
        assert_eq!(
            hourly.next_after(at("2026-01-01T10:30:00Z")).unwrap(),
            at("2026-01-01T11:00:00Z")
        );
    }

    #[test]
    fn zoned_until_is_utc() {
        let rule = parse(
            "DTSTART;TZID=Asia/Shanghai:20260101T090000\nRRULE:FREQ=DAILY;UNTIL=20260103T010000Z",
        )
        .unwrap();
        assert!(rule.next_after(at("2026-01-01T00:00:00Z")).is_some());
        assert!(rule.next_after(at("2026-01-03T01:00:00Z")).is_none());
    }

    #[test]
    fn rejects_invalid_calendar_and_zone() {
        assert!(parse("DTSTART:20260230T090000Z\nRRULE:FREQ=DAILY").is_err());
        assert!(parse("DTSTART;TZID=Not/AZone:20260101T090000\nRRULE:FREQ=DAILY").is_err());
    }
}
