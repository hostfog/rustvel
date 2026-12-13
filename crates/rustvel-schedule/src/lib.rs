//! Task scheduling. Times are in `app.timezone` (UTC unless set), or a task's own
//! `.timezone("Europe/London")`; daylight saving is followed.
//!
//! ```ignore
//! // at boot
//! schedule::command("report:send").daily_at("09:00");
//! schedule::call("prune sessions", || async { prune().await }).hourly().without_overlapping();
//! ```
//!
//! On the server, one cron line runs whatever is due each minute:
//!
//! ```text
//! * * * * * cd /path/to/app && ./app schedule:run >> /dev/null 2>&1
//! ```

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use rustvel_core::time::DateTime;

type TaskFn = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

#[derive(Clone)]
pub enum Action {
    /// A console command and its arguments, run by the app.
    Command(String, Vec<String>),
    Call(TaskFn),
}

#[derive(Clone)]
pub struct Task {
    pub name: String,
    pub action: Action,
    pub cron: Cron,
    pub without_overlapping: bool,
    /// An IANA zone such as `Europe/London`; `None` uses `app.timezone`.
    pub timezone: Option<String>,
}

static TASKS: Mutex<Vec<Task>> = Mutex::new(Vec::new());

fn tasks() -> std::sync::MutexGuard<'static, Vec<Task>> {
    TASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Schedules a console command: `schedule::command("emails:send --force")`.
pub fn command(line: &str) -> Frequency {
    let mut parts = line.split_whitespace().map(str::to_string);
    let name = parts.next().unwrap_or_default();
    add(line, Action::Command(name, parts.collect()))
}

/// Schedules a function.
pub fn call<F, Fut, E>(name: &str, f: F) -> Frequency
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<(), E>> + Send + 'static,
    E: std::fmt::Display,
{
    let run: TaskFn = Arc::new(move || {
        let fut = f();
        Box::pin(async move { fut.await.map_err(|e| e.to_string()) })
    });
    add(name, Action::Call(run))
}

fn add(name: &str, action: Action) -> Frequency {
    let mut all = tasks();
    all.push(Task {
        name: name.to_string(),
        action,
        cron: Cron::parse("* * * * *").expect("valid"),
        without_overlapping: false,
        timezone: None,
    });
    Frequency { index: all.len() - 1 }
}

/// Every task, for `schedule:list`.
pub fn all() -> Vec<Task> {
    tasks().clone()
}

/// The tasks due at `now` (UTC), each judged by the clock in its own time zone.
pub fn due(now: &DateTime) -> Vec<Task> {
    let default: String = rustvel_core::config::get_or("app.timezone", "UTC".to_string());
    tasks().iter().filter(|t| t.cron.matches(&local(now, t.timezone.as_deref().unwrap_or(&default)))).cloned().collect()
}

/// The wall-clock time in `zone` at the UTC moment `utc`. An unknown zone counts as UTC.
pub fn local(utc: &DateTime, zone: &str) -> DateTime {
    use chrono::{Datelike, TimeZone, Timelike};
    let Ok(tz) = zone.parse::<chrono_tz::Tz>() else {
        if zone != "UTC" {
            tracing::warn!("unknown time zone `{zone}`; using UTC");
        }
        return *utc;
    };
    let Some(t) = tz.timestamp_opt(utc.to_unix(), 0).single() else { return *utc };
    DateTime { year: t.year(), month: t.month(), day: t.day(), hour: t.hour(), minute: t.minute(), second: t.second() }
}

/// Removes every task. For tests.
pub fn clear() {
    tasks().clear();
}

/// Sets when a task runs. Each call replaces the last.
pub struct Frequency {
    index: usize,
}

impl Frequency {
    fn set(self, expr: &str) -> Self {
        let cron = Cron::parse(expr).unwrap_or_else(|e| panic!("bad schedule `{expr}`: {e}"));
        tasks()[self.index].cron = cron;
        self
    }

    fn hm(time: &str) -> (u32, u32) {
        let (h, m) = time.split_once(':').unwrap_or((time, "0"));
        // A typo (`9.30`, `9:3O`) must fail loudly at boot, not quietly run at midnight.
        let (h, m): (u32, u32) = match (h.trim().parse(), m.trim().parse()) {
            (Ok(h), Ok(m)) => (h, m),
            _ => panic!("`{time}` isn't a time of day"),
        };
        assert!(h < 24 && m < 60, "`{time}` isn't a time of day");
        (h, m)
    }

    /// Any cron expression: minute hour day-of-month month day-of-week.
    pub fn cron(self, expr: &str) -> Self {
        self.set(expr)
    }
    pub fn every_minute(self) -> Self {
        self.set("* * * * *")
    }
    pub fn every_five_minutes(self) -> Self {
        self.set("*/5 * * * *")
    }
    pub fn every_ten_minutes(self) -> Self {
        self.set("*/10 * * * *")
    }
    pub fn every_fifteen_minutes(self) -> Self {
        self.set("*/15 * * * *")
    }
    pub fn every_thirty_minutes(self) -> Self {
        self.set("*/30 * * * *")
    }
    pub fn hourly(self) -> Self {
        self.set("0 * * * *")
    }
    pub fn hourly_at(self, minute: u32) -> Self {
        self.set(&format!("{minute} * * * *"))
    }
    pub fn daily(self) -> Self {
        self.set("0 0 * * *")
    }
    /// `daily_at("13:30")`.
    pub fn daily_at(self, time: &str) -> Self {
        let (h, m) = Self::hm(time);
        self.set(&format!("{m} {h} * * *"))
    }
    pub fn twice_daily(self, first_hour: u32, second_hour: u32) -> Self {
        self.set(&format!("0 {first_hour},{second_hour} * * *"))
    }
    /// Sundays at midnight.
    pub fn weekly(self) -> Self {
        self.set("0 0 * * 0")
    }
    /// `weekly_on(1, "08:00")`: Mondays at 8. 0 is Sunday.
    pub fn weekly_on(self, weekday: u32, time: &str) -> Self {
        let (h, m) = Self::hm(time);
        self.set(&format!("{m} {h} * * {weekday}"))
    }
    pub fn monthly(self) -> Self {
        self.set("0 0 1 * *")
    }
    pub fn monthly_on(self, day: u32, time: &str) -> Self {
        let (h, m) = Self::hm(time);
        self.set(&format!("{m} {h} {day} * *"))
    }
    /// Keeps the time already set, on Monday to Friday only.
    pub fn weekdays(self) -> Self {
        self.days("1-5")
    }
    pub fn weekends(self) -> Self {
        self.days("0,6")
    }

    fn days(self, days: &str) -> Self {
        let current = tasks()[self.index].cron.source.clone();
        let mut fields: Vec<&str> = current.split_whitespace().collect();
        fields[4] = days;
        let expr = fields.join(" ");
        self.set(&expr)
    }

    /// Reads the schedule's times on this zone's clock: `.daily_at("09:00").timezone("Europe/London")`.
    pub fn timezone(self, zone: &str) -> Self {
        assert!(zone.parse::<chrono_tz::Tz>().is_ok(), "`{zone}` isn't a time zone name like Europe/London");
        tasks()[self.index].timezone = Some(zone.to_string());
        self
    }

    /// Skips a run while the last one is still going (on this server).
    pub fn without_overlapping(self) -> Self {
        tasks()[self.index].without_overlapping = true;
        self
    }
}

/// A parsed five-field cron expression.
#[derive(Debug, Clone)]
pub struct Cron {
    pub source: String,
    minutes: Vec<u32>,
    hours: Vec<u32>,
    days: Vec<u32>,
    months: Vec<u32>,
    weekdays: Vec<u32>,
    any_day: bool,
    any_weekday: bool,
}

impl Cron {
    pub fn parse(expr: &str) -> Result<Self, String> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        let [m, h, d, mo, w] = fields[..] else { return Err("a cron expression has five fields".into()) };
        let mut weekdays = field(w, 0, 7)?;
        if weekdays.contains(&7) {
            weekdays.push(0);
        }
        Ok(Self {
            source: expr.to_string(),
            minutes: field(m, 0, 59)?,
            hours: field(h, 0, 23)?,
            days: field(d, 1, 31)?,
            months: field(mo, 1, 12)?,
            weekdays,
            any_day: d == "*",
            any_weekday: w == "*",
        })
    }

    pub fn matches(&self, t: &DateTime) -> bool {
        let day = self.days.contains(&t.day);
        let weekday = self.weekdays.contains(&t.weekday());
        // Cron's rule: when both day fields are restricted, either may match.
        let day_ok = match (self.any_day, self.any_weekday) {
            (true, true) => true,
            (false, true) => day,
            (true, false) => weekday,
            (false, false) => day || weekday,
        };
        self.minutes.contains(&t.minute) && self.hours.contains(&t.hour) && self.months.contains(&t.month) && day_ok
    }
}

/// `*`, `5`, `1-5`, `*/15`, `0-30/10` and lists of those.
fn field(text: &str, min: u32, max: u32) -> Result<Vec<u32>, String> {
    let mut out = Vec::new();
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().map_err(|_| format!("bad step in `{part}`"))?),
            None => (part, 1),
        };
        if step == 0 {
            return Err(format!("step 0 in `{part}`"));
        }
        let (lo, hi) = match range {
            "*" => (min, max),
            r => match r.split_once('-') {
                Some((a, b)) => (num(a, min, max)?, num(b, min, max)?),
                None => {
                    let n = num(r, min, max)?;
                    (n, if part.contains('/') { max } else { n })
                }
            },
        };
        out.extend((lo..=hi).step_by(step as usize));
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn num(text: &str, min: u32, max: u32) -> Result<u32, String> {
    let n: u32 = text.parse().map_err(|_| format!("`{text}` isn't a number"))?;
    if n < min || n > max {
        return Err(format!("{n} is outside {min}-{max}"));
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime {
        DateTime::parse(text).unwrap()
    }

    #[test]
    fn parses_cron() {
        let c = Cron::parse("*/15 9-17 * * 1-5").unwrap();
        assert!(c.matches(&at("2026-11-30 09:45:00")), "a Monday");
        assert!(!c.matches(&at("2026-11-30 09:50:00")));
        assert!(!c.matches(&at("2026-11-29 09:45:00")), "a Sunday");
        assert!(Cron::parse("0 0 1,15 * 7").unwrap().matches(&at("2026-11-29 00:00:00")), "7 is Sunday too");
        assert!(Cron::parse("61 * * * *").is_err());
        assert!(Cron::parse("* * *").is_err());
    }

    /// The task list is global, so the checks that use it run in one test.
    #[test]
    fn frequencies_and_time_zones() {
        frequencies();
        time_zones_follow_summer_time();
    }

    fn time_zones_follow_summer_time() {
        clear();
        command("london").daily_at("09:00").timezone("Europe/London");
        // 09:00 in London is 08:00 UTC in summer and 09:00 UTC in winter.
        assert_eq!(due(&at("2026-07-01 08:00:00")).len(), 1);
        assert!(due(&at("2026-07-01 09:00:00")).is_empty());
        assert_eq!(due(&at("2026-12-01 09:00:00")).len(), 1);
        assert_eq!(local(&at("2026-07-01 08:00:00"), "Asia/Kolkata").to_string(), "2026-07-01 13:30:00");
    }

    fn frequencies() {
        clear();
        command("report:send --all").daily_at("09:30").weekdays();
        call("tidy", || async { Ok::<(), String>(()) }).every_five_minutes().without_overlapping();
        let monday_930 = at("2026-11-30 09:30:00");
        let names: Vec<String> = due(&monday_930).into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["report:send --all", "tidy"]);
        assert!(due(&at("2026-11-29 09:30:00")).iter().all(|t| t.name == "tidy"), "not on Sunday");
        let Action::Command(name, args) = &all()[0].action else { panic!() };
        assert_eq!((name.as_str(), args.as_slice()), ("report:send", &["--all".to_string()][..]));
        assert!(all()[1].without_overlapping);
    }
}
