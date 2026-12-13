use std::net::IpAddr;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

pub(crate) struct Rule {
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
}

/// What size rules measure: characters, the number itself, or items.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Text,
    Integer,
    Number,
    Boolean,
    List,
    File,
}

impl Kind {
    pub(crate) fn of(rules: &[Rule]) -> Self {
        let has = |n: &str| rules.iter().any(|r| r.name == n);
        if has("file") || has("image") || has("mimes") || has("mimetypes") {
            Self::File
        } else if has("integer") {
            Self::Integer
        } else if has("numeric") {
            Self::Number
        } else if has("boolean") {
            Self::Boolean
        } else if has("array") {
            Self::List
        } else {
            Self::Text
        }
    }
}

/// `required|max:120|in:a,b`. A `regex:` or `not_regex:` rule takes the rest of the line, since a pattern may hold `|`.
pub(crate) fn parse(spec: &str) -> Vec<Rule> {
    let mut rules = Vec::new();
    let mut rest = spec;
    while !rest.is_empty() {
        let (part, tail) = if rest.starts_with("regex:") || rest.starts_with("not_regex:") {
            (rest, "")
        } else {
            rest.split_once('|').unwrap_or((rest, ""))
        };
        rest = tail;
        let (name, args) = part.split_once(':').unwrap_or((part, ""));
        let args = match name {
            "regex" | "not_regex" => vec![args.to_string()],
            _ if args.is_empty() => Vec::new(),
            _ => args.split(',').map(|a| a.trim().to_string()).collect(),
        };
        if !name.trim().is_empty() {
            rules.push(Rule { name: name.trim().to_string(), args });
        }
    }
    rules
}

pub(crate) fn blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        // `parse` takes "NaN" and "inf", which aren't numbers a form means.
        Value::String(s) => s.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}

fn size(value: &Value, kind: Kind) -> f64 {
    match (kind, value) {
        // Files are measured in kilobytes.
        (Kind::File, v) => v.get("size").and_then(Value::as_f64).unwrap_or(0.0) / 1024.0,
        (Kind::Integer | Kind::Number, v) => number(v).unwrap_or(0.0),
        (_, Value::Array(a)) => a.len() as f64,
        (_, v) => text(v).chars().count() as f64,
    }
}

fn arg(rule: &Rule, i: usize) -> &str {
    rule.args.get(i).map(String::as_str).unwrap_or_else(|| panic!("validation rule `{}` needs an argument", rule.name))
}

fn arg_num(rule: &Rule, i: usize) -> f64 {
    arg(rule, i).parse().unwrap_or_else(|_| panic!("validation rule `{}` needs a number", rule.name))
}

fn re(pattern: &'static str, cell: &'static OnceLock<Regex>) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

/// Checks one rule. `Err` carries the message, already filled in.
pub(crate) fn check(
    rule: &Rule,
    field: &str,
    value: Option<&Value>,
    data: &Map<String, Value>,
    kind: Kind,
) -> Result<(), String> {
    let fail = |template: &str| Err(fill(template, field, rule, kind));

    match rule.name.as_str() {
        "required" => return if blank(value) { fail("The :attribute field is required.") } else { Ok(()) },
        "accepted" => {
            let yes = value.is_some_and(|v| matches!(text(v).as_str(), "yes" | "on" | "1" | "true"));
            return if yes { Ok(()) } else { fail("The :attribute field must be accepted.") };
        }
        // `unique` and `exists` need the database: the request checks them after these rules pass.
        "nullable" | "sometimes" | "bail" | "unique" | "exists" => return Ok(()),
        // Rules that apply even when the field is empty.
        "required_if"
        | "required_unless"
        | "required_with"
        | "required_with_all"
        | "required_without"
        | "required_without_all" => {
            let other = |i: usize| rule.args.get(i).and_then(|f| data.get(f.as_str()));
            let others_present = || rule.args.iter().filter(|f| !blank(data.get(f.as_str()))).count();
            let needed = match rule.name.as_str() {
                "required_if" => other(0).is_some_and(|v| rule.args[1..].contains(&text(v))),
                "required_unless" => !other(0).is_some_and(|v| rule.args[1..].contains(&text(v))),
                "required_with" => others_present() > 0,
                "required_with_all" => others_present() == rule.args.len(),
                "required_without" => others_present() < rule.args.len(),
                _ => others_present() == 0,
            };
            return if needed && blank(value) { fail("The :attribute field is required.") } else { Ok(()) };
        }
        "prohibited" => return if blank(value) { Ok(()) } else { fail("The :attribute field is prohibited.") },
        "prohibited_if" => {
            let hit =
                rule.args.first().and_then(|f| data.get(f.as_str())).is_some_and(|v| rule.args[1..].contains(&text(v)));
            return if hit && !blank(value) { fail("The :attribute field is prohibited.") } else { Ok(()) };
        }
        "present" => return if value.is_some() { Ok(()) } else { fail("The :attribute field must be present.") },
        "filled" => {
            return if value.is_some() && blank(value) {
                fail("The :attribute field must have a value.")
            } else {
                Ok(())
            }
        }
        "missing" => return if value.is_none() { Ok(()) } else { fail("The :attribute field must be missing.") },
        _ => {}
    }
    let Some(v) = value.filter(|_| !blank(value)) else { return Ok(()) };
    if let Some(custom) = crate::custom_rule(&rule.name) {
        return custom(v, &rule.args, data).map_err(|message| fill(&message, field, rule, kind));
    }
    let s = text(v);

    static EMAIL: OnceLock<Regex> = OnceLock::new();
    static UUID: OnceLock<Regex> = OnceLock::new();
    static DATE: OnceLock<Regex> = OnceLock::new();

    let ok = match rule.name.as_str() {
        "date_format" => matches_format(&s, arg(rule, 0)),
        "after" | "before" | "after_or_equal" | "before_or_equal" => {
            let other = compare_date(arg(rule, 0), data);
            match (to_unix(&s), other) {
                (Some(a), Some(b)) => match rule.name.as_str() {
                    "after" => a > b,
                    "before" => a < b,
                    "after_or_equal" => a >= b,
                    _ => a <= b,
                },
                _ => false,
            }
        }
        "distinct" => v.as_array().is_some_and(|items| {
            let mut seen: Vec<String> = items.iter().map(text).collect();
            let n = seen.len();
            seen.sort();
            seen.dedup();
            seen.len() == n
        }),
        "ascii" => s.is_ascii(),
        "decimal" => {
            let places = s.split_once('.').map_or(0, |(_, d)| d.len()) as f64;
            number(v).is_some()
                && (arg_num(rule, 0)..=rule.args.get(1).map_or(arg_num(rule, 0), |_| arg_num(rule, 1)))
                    .contains(&places)
        }
        "multiple_of" => number(v).is_some_and(|n| (n / arg_num(rule, 0)).fract().abs() < 1e-9),
        "ulid" => s.len() == 26 && s.chars().all(|c| c.is_ascii_alphanumeric() && !"ILOUilou".contains(c)),
        "mac_address" => {
            let parts: Vec<&str> = s.split([':', '-']).collect();
            parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
        }
        "timezone" => {
            s == "UTC" || (s.contains('/') && s.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c)))
        }
        "in_array" => {
            let target = arg(rule, 0).trim_end_matches(".*");
            data.get(target).and_then(Value::as_array).is_some_and(|items| items.iter().any(|i| text(i) == s))
        }
        "contains" => v.as_array().is_some_and(|items| rule.args.iter().all(|a| items.iter().any(|i| text(i) == *a))),
        "doesnt_start_with" => !rule.args.iter().any(|a| s.starts_with(a.as_str())),
        "doesnt_end_with" => !rule.args.iter().any(|a| s.ends_with(a.as_str())),
        "hex_color" => {
            let hex = s.strip_prefix('#').unwrap_or("");
            [3, 4, 6, 8].contains(&hex.len()) && hex.chars().all(|c| c.is_ascii_hexdigit())
        }
        "file" => is_file(v),
        // The type is whatever the browser claimed, so the extension (which decides how the file is served) must
        // look like an image too: `x.html` sent as `image/png` is not one.
        "image" => {
            is_file(v)
                && v["mime"].as_str().is_some_and(|m| m.starts_with("image/") && m != "image/svg+xml")
                && v["extension"].as_str().is_some_and(|e| {
                    ["jpg", "jpeg", "png", "gif", "bmp", "webp", "avif", "heic", "heif", "tif", "tiff", "ico"]
                        .contains(&e)
                })
        }
        "mimes" => {
            is_file(v)
                && v["extension"]
                    .as_str()
                    .is_some_and(|e| rule.args.iter().any(|a| a == e || (a == "jpg" && e == "jpeg")))
        }
        "mimetypes" => {
            is_file(v)
                && v["mime"].as_str().is_some_and(|m| {
                    rule.args.iter().any(|a| a == m || (a.ends_with("/*") && m.starts_with(&a[..a.len() - 1])))
                })
        }
        "string" => v.is_string(),
        "integer" => match v {
            Value::Number(n) => n.is_i64() || n.is_u64(),
            Value::String(s) => s.trim().parse::<i64>().is_ok(),
            _ => false,
        },
        "numeric" => number(v).is_some(),
        "boolean" => {
            matches!(v, Value::Bool(_))
                || matches!(s.as_str(), "0" | "1" | "true" | "false" | "on" | "off" | "yes" | "no")
        }
        "array" => v.is_array() || v.is_object(),
        "email" => re(r"^[^@\s]+@[^@\s]+\.[^@\s]+$", &EMAIL).is_match(&s),
        "url" => {
            (s.starts_with("http://") || s.starts_with("https://")) && !s.contains(char::is_whitespace) && s.len() > 8
        }
        "uuid" => {
            re(r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$", &UUID).is_match(&s)
        }
        // ASCII digits only: `valid_date` slices by byte, and `\d` would match other scripts' digits.
        "date" => {
            re(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}([ T][0-9]{2}:[0-9]{2}(:[0-9]{2})?)?$", &DATE).is_match(&s)
                && valid_date(&s)
        }
        "ip" => s.parse::<IpAddr>().is_ok(),
        "json" => serde_json::from_str::<Value>(&s).is_ok(),
        "alpha" => s.chars().all(char::is_alphabetic),
        "alpha_num" => s.chars().all(char::is_alphanumeric),
        "alpha_dash" => s.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_'),
        "lowercase" => s == s.to_lowercase(),
        "uppercase" => s == s.to_uppercase(),
        "min" => size(v, kind) >= arg_num(rule, 0),
        "max" => size(v, kind) <= arg_num(rule, 0),
        "size" => size(v, kind) == arg_num(rule, 0),
        "between" => (arg_num(rule, 0)..=arg_num(rule, 1)).contains(&size(v, kind)),
        "gt" | "gte" | "lt" | "lte" => {
            let n = number(v).unwrap_or(f64::NAN);
            let limit = arg_num(rule, 0);
            match rule.name.as_str() {
                "gt" => n > limit,
                "gte" => n >= limit,
                "lt" => n < limit,
                _ => n <= limit,
            }
        }
        "digits" => s.chars().all(|c| c.is_ascii_digit()) && s.len() as f64 == arg_num(rule, 0),
        "digits_between" => {
            s.chars().all(|c| c.is_ascii_digit()) && (arg_num(rule, 0)..=arg_num(rule, 1)).contains(&(s.len() as f64))
        }
        "in" => rule.args.contains(&s),
        "not_in" => !rule.args.contains(&s),
        "starts_with" => rule.args.iter().any(|a| s.starts_with(a.as_str())),
        "ends_with" => rule.args.iter().any(|a| s.ends_with(a.as_str())),
        "same" => data.get(arg(rule, 0)) == Some(v),
        "different" => data.get(arg(rule, 0)) != Some(v),
        "confirmed" => data.get(&format!("{field}_confirmation")) == Some(v),
        "regex" => Regex::new(trim_slashes(arg(rule, 0))).map(|r| r.is_match(&s)).unwrap_or(false),
        "not_regex" => Regex::new(trim_slashes(arg(rule, 0))).map(|r| !r.is_match(&s)).unwrap_or(false),
        other => panic!("unknown validation rule `{other}`"),
    };
    if ok {
        Ok(())
    } else {
        fail(message(&rule.name, kind))
    }
}

/// The `date_format` rule, with the common date letters: `Y-m-d`, `d/m/Y H:i`, `H:i:s`.
fn matches_format(text: &str, format: &str) -> bool {
    let mut pattern = String::from("^");
    for c in format.chars() {
        pattern.push_str(match c {
            'Y' => r"\d{4}",
            'y' | 'm' | 'd' | 'H' | 'i' | 's' => r"\d{2}",
            'n' | 'j' | 'G' => r"\d{1,2}",
            other => {
                pattern.push_str(&regex::escape(&other.to_string()));
                continue;
            }
        });
    }
    pattern.push('$');
    Regex::new(&pattern).is_ok_and(|r| r.is_match(text))
}

/// Seconds since 1970 for `2026-11-30`, `2026-11-30 18:55[:00]` or `2026-11-30T18:55:00Z`.
fn to_unix(text: &str) -> Option<i64> {
    let text = text.trim().trim_end_matches('Z');
    let (date, time) = text.split_once([' ', 'T']).unwrap_or((text, "00:00:00"));
    let t: Vec<i64> =
        time.split(':').map(|p| p.split('.').next().unwrap_or("0").parse().ok()).collect::<Option<_>>()?;
    let (y, m, day) = if date.contains('/') {
        // 30/11/2026, day first as in the UK
        let d: Vec<i64> = date.split('/').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let [day, m, y] = d[..] else { return None };
        (y, m, day)
    } else {
        let d: Vec<i64> = date.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let [y, m, day] = d[..] else { return None };
        (y, m, day)
    };
    // Days from civil, as in rustvel-core's time module.
    let y2 = y - i64::from(m <= 2);
    let era = y2.div_euclid(400);
    let yoe = y2.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(
        days * 86_400
            + t.first().copied().unwrap_or(0) * 3600
            + t.get(1).copied().unwrap_or(0) * 60
            + t.get(2).copied().unwrap_or(0),
    )
}

/// The other side of `after:`: `today`, `tomorrow`, `yesterday`, `now`, another field, or a date.
fn compare_date(arg: &str, data: &Map<String, Value>) -> Option<i64> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let today = now - now.rem_euclid(86_400);
    match arg {
        "now" => Some(now),
        "today" => Some(today),
        "tomorrow" => Some(today + 86_400),
        "yesterday" => Some(today - 86_400),
        field if data.contains_key(field) => to_unix(&text(&data[field])),
        date => to_unix(date),
    }
}

fn is_file(v: &Value) -> bool {
    v.get("_file").and_then(Value::as_bool) == Some(true)
}

/// Patterns are written as `/^[a-z]+$/`; Rust's regex wants them bare.
fn trim_slashes(pattern: &str) -> &str {
    pattern.strip_prefix('/').and_then(|p| p.strip_suffix('/')).unwrap_or(pattern)
}

fn valid_date(s: &str) -> bool {
    let (Ok(y), Ok(m), Ok(d)) = (s[0..4].parse::<u32>(), s[5..7].parse::<u32>(), s[8..10].parse::<u32>()) else {
        return false;
    };
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let date_ok = (1..=12).contains(&m) && d >= 1 && d <= days[m as usize - 1];
    // `2026-01-01 09:30` or `...T09:30:15`: the regex has already checked the shape.
    let time_ok = s.get(11..).filter(|t| !t.is_empty()).is_none_or(|t| {
        let parts: Vec<u32> = t.split(':').filter_map(|p| p.parse().ok()).collect();
        parts.first().is_some_and(|h| *h <= 23) && parts.iter().skip(1).all(|n| *n <= 59)
    });
    date_ok && time_ok
}

fn message(rule: &str, kind: Kind) -> &'static str {
    let unit = |text: &'static str, num: &'static str, list: &'static str| match kind {
        Kind::Integer | Kind::Number => num,
        Kind::List => list,
        Kind::File => match rule {
            "min" => "The :attribute field must be at least :min kilobytes.",
            "max" => "The :attribute field must not be greater than :max kilobytes.",
            "size" => "The :attribute field must be :size kilobytes.",
            _ => "The :attribute field must be between :min and :max kilobytes.",
        },
        _ => text,
    };
    match rule {
        "date_format" => "The :attribute field must match the format :value.",
        "after" => "The :attribute field must be a date after :value.",
        "before" => "The :attribute field must be a date before :value.",
        "after_or_equal" => "The :attribute field must be a date after or equal to :value.",
        "before_or_equal" => "The :attribute field must be a date before or equal to :value.",
        "distinct" => "The :attribute field has a duplicate value.",
        "ascii" => "The :attribute field must only contain single-byte alphanumeric characters and symbols.",
        "decimal" => "The :attribute field must have :value decimal places.",
        "multiple_of" => "The :attribute field must be a multiple of :value.",
        "ulid" => "The :attribute field must be a valid ULID.",
        "mac_address" => "The :attribute field must be a valid MAC address.",
        "timezone" => "The :attribute field must be a valid timezone.",
        "in_array" => "The :attribute field must exist in :other.",
        "contains" => "The :attribute field is missing a required value.",
        "doesnt_start_with" => "The :attribute field must not start with one of the following: :values.",
        "doesnt_end_with" => "The :attribute field must not end with one of the following: :values.",
        "hex_color" => "The :attribute field must be a valid hexadecimal color.",
        "file" => "The :attribute field must be a file.",
        "image" => "The :attribute field must be an image.",
        "mimes" | "mimetypes" => "The :attribute field must be a file of type: :values.",
        "string" => "The :attribute field must be a string.",
        "integer" => "The :attribute field must be an integer.",
        "numeric" => "The :attribute field must be a number.",
        "boolean" => "The :attribute field must be true or false.",
        "array" => "The :attribute field must be an array.",
        "email" => "The :attribute field must be a valid email address.",
        "url" => "The :attribute field must be a valid URL.",
        "uuid" => "The :attribute field must be a valid UUID.",
        "date" => "The :attribute field must be a valid date.",
        "ip" => "The :attribute field must be a valid IP address.",
        "json" => "The :attribute field must be a valid JSON string.",
        "alpha" => "The :attribute field must only contain letters.",
        "alpha_num" => "The :attribute field must only contain letters and numbers.",
        "alpha_dash" => "The :attribute field must only contain letters, numbers, dashes, and underscores.",
        "lowercase" => "The :attribute field must be lowercase.",
        "uppercase" => "The :attribute field must be uppercase.",
        "min" => unit(
            "The :attribute field must be at least :min characters.",
            "The :attribute field must be at least :min.",
            "The :attribute field must have at least :min items.",
        ),
        "max" => unit(
            "The :attribute field must not be greater than :max characters.",
            "The :attribute field must not be greater than :max.",
            "The :attribute field must not have more than :max items.",
        ),
        "size" => unit(
            "The :attribute field must be :size characters.",
            "The :attribute field must be :size.",
            "The :attribute field must contain :size items.",
        ),
        "between" => unit(
            "The :attribute field must be between :min and :max characters.",
            "The :attribute field must be between :min and :max.",
            "The :attribute field must have between :min and :max items.",
        ),
        "gt" => "The :attribute field must be greater than :value.",
        "gte" => "The :attribute field must be greater than or equal to :value.",
        "lt" => "The :attribute field must be less than :value.",
        "lte" => "The :attribute field must be less than or equal to :value.",
        "digits" => "The :attribute field must be :digits digits.",
        "digits_between" => "The :attribute field must be between :min and :max digits.",
        "in" | "not_in" => "The selected :attribute is invalid.",
        "starts_with" => "The :attribute field must start with one of the following: :values.",
        "ends_with" => "The :attribute field must end with one of the following: :values.",
        "same" => "The :attribute field must match :other.",
        "different" => "The :attribute field and :other must be different.",
        "confirmed" => "The :attribute field confirmation does not match.",
        _ => "The :attribute field format is invalid.",
    }
}

/// Fills `:attribute` and the rule's placeholders.
pub(crate) fn fill(template: &str, field: &str, rule: &Rule, _kind: Kind) -> String {
    let attribute = field.rsplit('.').next().unwrap_or(field).replace('_', " ");
    let first = rule.args.first().cloned().unwrap_or_default();
    let second = rule.args.get(1).cloned().unwrap_or_default();
    let (min, max) = match rule.name.as_str() {
        "between" | "digits_between" => (first.clone(), second),
        "min" => (first.clone(), String::new()),
        _ => (String::new(), first.clone()),
    };
    // `:values` before `:value`, which is a prefix of it.
    template
        .replace(":attribute", &attribute)
        .replace(":min", &min)
        .replace(":max", &max)
        .replace(":size", &first)
        .replace(":digits", &first)
        .replace(":values", &rule.args.join(", "))
        .replace(":value", &first)
        .replace(":other", &first.replace('_', " "))
}

/// Form values arrive as text: give typed fields their real type.
pub(crate) fn coerce(value: &Value, kind: Kind) -> Value {
    let Value::String(s) = value else { return value.clone() };
    let s = s.trim();
    match kind {
        Kind::Integer => s.parse::<i64>().map(Value::from).unwrap_or_else(|_| value.clone()),
        Kind::Number => s
            .parse::<i64>()
            .map(Value::from)
            .or_else(|_| s.parse::<f64>().map(Value::from))
            .unwrap_or_else(|_| value.clone()),
        Kind::Boolean => Value::Bool(matches!(s, "1" | "true" | "on" | "yes")),
        _ => value.clone(),
    }
}
