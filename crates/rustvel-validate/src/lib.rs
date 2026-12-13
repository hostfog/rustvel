//! Validation.
//!
//! ```ignore
//! let data = validate(&input, &[
//!     ("title", "required|string|max:120"),
//!     ("email", "required|email"),
//!     ("age", "nullable|integer|between:18,120"),
//! ])?;
//! ```
//!
//! Empty optional fields skip their other rules. The validated data holds only the fields that had
//! rules, with `integer`, `numeric` and `boolean` fields turned from form strings into real numbers and booleans.

mod errors;
mod rules;

use serde_json::{Map, Value};

pub use errors::Errors;

/// A type that knows its own rules. `#[derive(Validate)]` writes this from `#[validate("...")]` on each field.
pub trait Validate {
    fn rules() -> Vec<(&'static str, &'static str)>;

    /// Custom messages, keyed `field.rule` or just `rule`.
    fn messages() -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }
}

pub fn validate(data: &Map<String, Value>, rules: &[(&str, &str)]) -> Result<Map<String, Value>, Errors> {
    validate_with(data, rules, &[])
}

/// Like [`validate`], with custom messages keyed `field.rule` or `rule`. `:attribute` and the rule's own
/// placeholders (`:max`, `:min`, `:other`, ...) are filled in.
pub fn validate_with(
    data: &Map<String, Value>,
    rules: &[(&str, &str)],
    messages: &[(&str, &str)],
) -> Result<Map<String, Value>, Errors> {
    let mut errors = Errors::default();
    let mut valid = Map::new();

    for (field, spec) in rules {
        let parsed = rules::parse(spec);
        let value = lookup(data, field);
        let kind = rules::Kind::of(&parsed);

        for rule in &parsed {
            if let Err(message) = rules::check(rule, field, value, data, kind) {
                let custom = messages
                    .iter()
                    .find(|(key, _)| *key == format!("{field}.{}", rule.name) || *key == rule.name)
                    .map(|(_, m)| rules::fill(m, field, rule, kind));
                errors.add(field, custom.unwrap_or(message));
                if rule.name == "required" {
                    break;
                }
            }
        }

        if !field.contains('.') {
            let empty_text = matches!(value, Some(Value::String(_))) && rules::blank(value);
            if empty_text && matches!(kind, rules::Kind::Integer | rules::Kind::Number) {
                // A form's empty number box is "no value": `""` can't become an `Option<u8>`.
                valid.insert(field.to_string(), Value::Null);
            } else if let Some(v) = value.filter(|v| !v.is_null()) {
                valid.insert(field.to_string(), rules::coerce(v, kind));
            } else if parsed.iter().any(|r| r.name == "nullable") && value.is_some() {
                valid.insert(field.to_string(), Value::Null);
            }
        } else if let Some(v) = value {
            copy_path(&mut valid, data, field, v);
        }
    }

    if errors.is_empty() {
        Ok(valid)
    } else {
        Err(errors)
    }
}

/// Validates and turns the data into `T`.
pub fn validate_into<T: Validate + serde::de::DeserializeOwned>(data: &Map<String, Value>) -> Result<T, Errors> {
    let rules = T::rules();
    let messages = T::messages();
    let valid = validate_with(data, &rules, &messages)?;
    serde_json::from_value(Value::Object(valid)).map_err(|err| {
        let mut errors = Errors::default();
        errors.add("_form", format!("The data couldn't be read: {err}"));
        errors
    })
}

/// A rule of your own: `(value, args, all the data) -> Ok(())` or the message, with `:attribute` filled in.
pub type CustomRule = fn(&Value, &[String], &Map<String, Value>) -> Result<(), String>;

static CUSTOM: std::sync::RwLock<Vec<(String, CustomRule)>> = std::sync::RwLock::new(Vec::new());

/// Adds a rule usable by name in any rule string: `validate::rule("uppercase", uppercase)`, then
/// `"required|uppercase"`. Arguments come after a colon as usual: `"divisible_by:3"`.
pub fn rule(name: &str, check: CustomRule) {
    CUSTOM.write().unwrap_or_else(|e| e.into_inner()).push((name.to_string(), check));
}

pub(crate) fn custom_rule(name: &str) -> Option<CustomRule> {
    CUSTOM.read().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|(n, _)| n == name).map(|(_, f)| *f)
}

/// The rules that need the database, as `(field, rule, args)`: `unique:users,email` and `exists:tags,id`.
pub fn database_rules(rules: &[(&str, &str)]) -> Vec<(String, String, Vec<String>)> {
    rules
        .iter()
        .flat_map(|(field, spec)| {
            rules::parse(spec)
                .into_iter()
                .filter(|r| r.name == "unique" || r.name == "exists")
                .map(move |r| (field.to_string(), r.name, r.args))
        })
        .collect()
}

/// A message for a rule checked outside this crate, custom messages first.
pub fn message_for(field: &str, rule: &str, default: &str, messages: &[(&str, &str)]) -> String {
    let template = messages
        .iter()
        .find(|(key, _)| *key == format!("{field}.{rule}") || *key == rule)
        .map(|(_, m)| *m)
        .unwrap_or(default);
    template.replace(":attribute", &field.rsplit('.').next().unwrap_or(field).replace('_', " "))
}

/// Finds `a.b.c` in nested objects.
/// Puts just `field` (`address.city`) into the validated data, not its siblings. A path through a list
/// (`items.0.name`) copies the whole top-level list, since a list can't be filled in index by index.
fn copy_path(valid: &mut Map<String, Value>, data: &Map<String, Value>, field: &str, value: &Value) {
    let parts: Vec<&str> = field.split('.').collect();
    let through_list = (1..parts.len()).any(|i| matches!(lookup(data, &parts[..i].join(".")), Some(Value::Array(_))));
    if through_list {
        if let Some(v) = data.get(parts[0]) {
            valid.insert(parts[0].to_string(), v.clone());
        }
        return;
    }
    let mut map = valid;
    for part in &parts[..parts.len() - 1] {
        let entry = map.entry(part.to_string()).or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        map = entry.as_object_mut().expect("just made an object");
    }
    map.insert(parts[parts.len() - 1].to_string(), value.clone());
}

fn lookup<'a>(data: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    let mut parts = field.split('.');
    let mut current = data.get(parts.next()?)?;
    for part in parts {
        current = match current {
            Value::Object(map) => map.get(part)?,
            Value::Array(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

#[cfg(test)]
mod tests;
