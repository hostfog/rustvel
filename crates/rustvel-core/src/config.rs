//! App configuration: every `config/*.toml` file, read once at start.
//!
//! `config/app.toml` becomes the `app` section, so `name = "Blog"` in it is read as `config::get("app.name")`.
//! String values may name environment variables: `"${APP_PORT}"` or with a default, `"${APP_PORT:8000}"`.

use std::path::Path;
use std::sync::RwLock;
use std::{env, fs, io};

use serde::de::DeserializeOwned;
use toml::{Table, Value};

static CONFIG: RwLock<Option<&'static Config>> = RwLock::new(None);

#[derive(Debug, Default, Clone)]
pub struct Config {
    root: Table,
}

impl Config {
    /// Reads every `.toml` file in `dir`. A missing folder gives an empty config.
    pub fn load(dir: impl AsRef<Path>) -> io::Result<Self> {
        let mut root = Table::new();
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self { root }),
            Err(err) => return Err(err),
        };
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "toml") {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let mut table: Table = fs::read_to_string(&path)?
                .parse()
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {err}", path.display())))?;
            expand_table(&mut table);
            root.insert(name.to_string(), Value::Table(table));
        }
        Ok(Self { root })
    }

    /// Builds a config from TOML text, one section per `(name, text)` pair. Handy in tests.
    pub fn from_sections<'a>(sections: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut root = Table::new();
        for (name, text) in sections {
            let mut table: Table = text.parse().expect("valid TOML");
            expand_table(&mut table);
            root.insert(name.to_string(), Value::Table(table));
        }
        Self { root }
    }

    /// Every section, as read: for `config:show`.
    pub fn sections(&self) -> &Table {
        &self.root
    }

    /// The raw value at a dotted key such as `app.name`.
    pub fn value(&self, key: &str) -> Option<&Value> {
        let mut parts = key.split('.');
        let mut current = self.root.get(parts.next()?)?;
        for part in parts {
            current = current.as_table()?.get(part)?;
        }
        Some(current)
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.value(key)?.clone();
        match value {
            // `${MAIL_PASSWORD}` set to `123456` reads as a number, but it's still a string to whoever wants one.
            Value::Integer(_) | Value::Boolean(_) => {
                value.clone().try_into().ok().or_else(|| Value::String(value.to_string()).try_into().ok())
            }
            _ => value.try_into().ok(),
        }
    }
}

/// Makes `config` the one the whole app reads. Only the first call counts.
/// Makes `config` the app's config. Called once at boot; tests may call it again to swap settings.
pub fn set(config: Config) {
    // Leaked on purpose: `current()` hands out `&'static` references, and a config is set once or twice.
    *CONFIG.write().unwrap_or_else(|e| e.into_inner()) = Some(Box::leak(Box::new(config)));
}

/// Sets the config unless one is set already: how the app loads its files, leaving a test's own config in place.
pub fn set_if_unset(config: Config) {
    let mut slot = CONFIG.write().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(Box::leak(Box::new(config)));
    }
}

/// The app's config, or an empty one before [`set`] is called.
pub fn current() -> &'static Config {
    if let Some(config) = *CONFIG.read().unwrap_or_else(|e| e.into_inner()) {
        return config;
    }
    let mut slot = CONFIG.write().unwrap_or_else(|e| e.into_inner());
    slot.get_or_insert_with(|| Box::leak(Box::new(Config::default())))
}

pub fn get<T: DeserializeOwned>(key: &str) -> Option<T> {
    current().get(key)
}

/// The value at `key`, or `default` when it's missing or the wrong type.
pub fn get_or<T: DeserializeOwned>(key: &str, default: T) -> T {
    get(key).unwrap_or(default)
}

fn expand_table(table: &mut Table) {
    for (_, value) in table.iter_mut() {
        expand(value);
    }
}

fn expand(value: &mut Value) {
    match value {
        Value::String(s) if s.contains("${") => *value = expand_string(s),
        Value::Table(t) => expand_table(t),
        Value::Array(items) => items.iter_mut().for_each(expand),
        _ => {}
    }
}

/// Fills in `${VAR}` and `${VAR:default}`. When the whole string is one placeholder, the result keeps its natural
/// type, so `"${APP_PORT:8000}"` reads as the number 8000.
fn expand_string(s: &str) -> Value {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        let Some(len) = rest[start..].find('}') else { break };
        out.push_str(&rest[..start]);
        let inner = &rest[start + 2..start + len];
        let (name, default) = inner.split_once(':').unwrap_or((inner, ""));
        out.push_str(&env::var(name).unwrap_or_else(|_| default.to_string()));
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);

    let whole = s.starts_with("${") && s.ends_with('}') && s.matches("${").count() == 1;
    if whole {
        // Only when nothing is lost: `007` stays the text "007".
        if let Some(n) = out.parse::<i64>().ok().filter(|n| n.to_string() == out) {
            return Value::Integer(n);
        }
        if let Ok(b) = out.parse::<bool>() {
            return Value::Boolean(b);
        }
    }
    Value::String(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_that_look_like_numbers_still_read_as_text() {
        env::set_var("RUSTVEL_TEST_SECRET", "123456");
        env::set_var("RUSTVEL_TEST_PIN", "007");
        let config = Config::from_sections([(
            "mail",
            "password = \"${RUSTVEL_TEST_SECRET}\"\npin = \"${RUSTVEL_TEST_PIN}\"\nport = \"${RUSTVEL_TEST_NOPE:587}\"",
        )]);
        assert_eq!(config.get::<String>("mail.password").as_deref(), Some("123456"));
        assert_eq!(config.get::<String>("mail.pin").as_deref(), Some("007"));
        assert_eq!(config.get::<u16>("mail.port"), Some(587));
    }

    #[test]
    fn reads_dotted_keys() {
        let config = Config::from_sections([("app", "name = \"Blog\"\n[mail]\nport = 587")]);
        assert_eq!(config.get::<String>("app.name").as_deref(), Some("Blog"));
        assert_eq!(config.get::<u16>("app.mail.port"), Some(587));
        assert_eq!(config.get::<String>("app.missing"), None);
        assert_eq!(config.get::<String>("nope.name"), None);
    }

    #[test]
    fn fills_in_environment_variables() {
        env::set_var("RUSTVEL_TEST_NAME", "Shop");
        let config = Config::from_sections([(
            "app",
            r#"
            name = "${RUSTVEL_TEST_NAME}"
            title = "Welcome to ${RUSTVEL_TEST_NAME}!"
            port = "${RUSTVEL_TEST_UNSET:8000}"
            debug = "${RUSTVEL_TEST_UNSET:true}"
            "#,
        )]);
        assert_eq!(config.get::<String>("app.name").as_deref(), Some("Shop"));
        assert_eq!(config.get::<String>("app.title").as_deref(), Some("Welcome to Shop!"));
        assert_eq!(config.get::<u16>("app.port"), Some(8000));
        assert_eq!(config.get::<bool>("app.debug"), Some(true));
    }
}
