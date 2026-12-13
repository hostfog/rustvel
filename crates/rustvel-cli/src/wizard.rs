//! The questions `rustvel new` asks, and what the answers can also be given as flags.
//!
//! ```text
//! rustvel new                       asks everything
//! rustvel new shop --yes            no questions: the recommended defaults
//! rustvel new shop --react --ssr --db postgres --docker
//! rustvel new shop --api           (backend only)
//! ```
//!
//! With no terminal to ask on (a script, CI), anything not given as a flag takes its default.

use std::io::IsTerminal;
use std::path::PathBuf;

use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, Select};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Frontend {
    /// React and TypeScript pages through Inertia.
    React,
    /// A React single-page app talking to JSON.
    Spa,
    Vue,
    /// Templates with interactive parts written in Rust.
    Live,
    /// Templates only.
    Plain,
    /// No pages at all: JSON and tokens.
    Api,
}

impl Frontend {
    pub(crate) const ALL: [Frontend; 6] =
        [Frontend::React, Frontend::Spa, Frontend::Vue, Frontend::Live, Frontend::Plain, Frontend::Api];

    fn key(self) -> &'static str {
        match self {
            Self::React => "react",
            Self::Spa => "spa",
            Self::Vue => "vue",
            Self::Live => "live",
            Self::Plain => "plain",
            Self::Api => "api",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == key)
    }

    fn describe(self) -> &'static str {
        match self {
            Self::React => "React + TypeScript + Tailwind CSS (pages in React, routes in Rust)",
            Self::Spa => "React single-page app (React Router, JSON from Rust)",
            Self::Vue => "Vue (pages in Vue, routes in Rust)",
            Self::Live => "Live pages (templates with interactive parts written in Rust, no JavaScript build)",
            Self::Plain => "Plain pages (templates only)",
            Self::Api => "API only (JSON and tokens, no pages)",
        }
    }

    /// Whether the app has a `package.json`.
    pub(crate) fn uses_node(self) -> bool {
        !matches!(self, Self::Live | Self::Plain | Self::Api)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::React => "React, TypeScript, Tailwind CSS",
            Self::Spa => "React single-page app, TypeScript, Tailwind CSS",
            Self::Vue => "Vue",
            Self::Live => "live pages",
            Self::Plain => "plain pages",
            Self::Api => "API only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Database {
    Sqlite,
    Postgres,
    Mysql,
}

impl Database {
    const ALL: [Database; 3] = [Database::Sqlite, Database::Postgres, Database::Mysql];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.key() == key || (key == "postgresql" && *d == Self::Postgres))
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Sqlite => "SQLite (a file, nothing to set up)",
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL or MariaDB",
        }
    }
}

/// Everything `rustvel new` needs to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choices {
    pub(crate) name: String,
    pub(crate) frontend: Frontend,
    pub(crate) ssr: bool,
    pub(crate) database: Database,
    pub(crate) docker: bool,
    pub(crate) install: bool,
    pub(crate) git: bool,
    /// Where Rustvel itself is, when the app should build against a checkout instead of a published version.
    pub(crate) path: Option<String>,
}

impl Choices {
    /// The recommended setup.
    pub(crate) fn recommended(name: &str) -> Self {
        Self {
            name: name.to_string(),
            frontend: Frontend::React,
            ssr: false,
            database: Database::Sqlite,
            docker: false,
            install: true,
            git: true,
            path: None,
        }
    }

    /// A one-line summary, as shown before the app is made.
    pub(crate) fn summary(&self) -> String {
        let mut parts = vec![self.frontend.label().to_string()];
        if self.ssr {
            parts.push("server-side rendering".into());
        }
        parts.push(self.database.describe().split(" (").next().unwrap_or("").to_string());
        if self.docker {
            parts.push("Docker".into());
        }
        parts.join(", ")
    }
}

/// What the flags said; anything they left out is asked about, or defaulted.
#[derive(Debug, Default, Clone)]
struct Given {
    name: Option<String>,
    frontend: Option<Frontend>,
    ssr: Option<bool>,
    database: Option<Database>,
    docker: Option<bool>,
    install: Option<bool>,
    git: Option<bool>,
    path: Option<String>,
    yes: bool,
    reset: bool,
}

fn parse(args: &[String]) -> Result<Given, String> {
    let mut given = Given::default();
    let mut it = args.iter().peekable();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--yes" | "-y" => given.yes = true,
            "--react" => given.frontend = Some(Frontend::React),
            "--spa" => given.frontend = Some(Frontend::Spa),
            "--vue" => given.frontend = Some(Frontend::Vue),
            "--live" => given.frontend = Some(Frontend::Live),
            "--plain" => given.frontend = Some(Frontend::Plain),
            "--api" => given.frontend = Some(Frontend::Api),
            "--ssr" => given.ssr = Some(true),
            "--no-ssr" => given.ssr = Some(false),
            "--docker" => given.docker = Some(true),
            "--no-docker" => given.docker = Some(false),
            "--no-install" => given.install = Some(false),
            "--install" => given.install = Some(true),
            "--no-git" => given.git = Some(false),
            "--git" => given.git = Some(true),
            "--reset-preferences" => given.reset = true,
            "--db" | "--database" => {
                let value = it.next().ok_or("--db needs a value: sqlite, postgres or mysql")?;
                given.database =
                    Some(Database::from_key(value).ok_or_else(|| {
                        format!("`{value}` isn't a database Rustvel knows: sqlite, postgres or mysql")
                    })?);
            }
            "--path" => given.path = Some(it.next().ok_or("--path needs a folder")?.clone()),
            flag if flag.starts_with('-') => return Err(format!("Unknown option `{flag}`. See `rustvel --help`.")),
            name => {
                if given.name.replace(name.to_string()).is_some() {
                    return Err("Give one name for the app.".into());
                }
            }
        }
    }
    if given.ssr == Some(true) && given.frontend.is_some_and(|f| f != Frontend::React) {
        return Err("--ssr works with the React kit (--react).".into());
    }
    Ok(given)
}

// ---- remembered answers

fn preferences_file() -> Option<PathBuf> {
    let dir = std::env::var_os("RUSTVEL_CONFIG_DIR").map(PathBuf::from).or_else(|| {
        std::env::var_os("XDG_CONFIG_HOME")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("rustvel"))
    })?;
    Some(dir.join("new.toml"))
}

fn save(choices: &Choices) {
    let Some(file) = preferences_file() else { return };
    let text = format!(
        "frontend = \"{}\"\nssr = {}\ndatabase = \"{}\"\ndocker = {}\n",
        choices.frontend.key(),
        choices.ssr,
        choices.database.key(),
        choices.docker
    );
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, text);
}

fn remembered(name: &str) -> Option<Choices> {
    let text = std::fs::read_to_string(preferences_file()?).ok()?;
    let table: toml::Table = text.parse().ok()?;
    let mut choices = Choices::recommended(name);
    choices.frontend = table.get("frontend")?.as_str().and_then(Frontend::from_key)?;
    choices.ssr = table.get("ssr")?.as_bool()?;
    choices.database = table.get("database")?.as_str().and_then(Database::from_key)?;
    choices.docker = table.get("docker")?.as_bool()?;
    Some(choices)
}

// ---- the questions

fn ask_error(err: dialoguer::Error) -> String {
    format!("couldn't read your answer: {err}")
}

fn pick<T: Copy>(theme: &ColorfulTheme, prompt: &str, items: &[(T, String)], default: usize) -> Result<T, String> {
    let labels: Vec<&str> = items.iter().map(|(_, l)| l.as_str()).collect();
    let at =
        Select::with_theme(theme).with_prompt(prompt).items(&labels).default(default).interact().map_err(ask_error)?;
    Ok(items[at].0)
}

fn yes_no(theme: &ColorfulTheme, prompt: &str, default: bool) -> Result<bool, String> {
    Confirm::with_theme(theme).with_prompt(prompt).default(default).interact().map_err(ask_error)
}

fn have(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Turns the flags, and where needed the person's answers, into the choices.
pub(crate) fn resolve(args: &[String]) -> Result<Choices, String> {
    let given = parse(args)?;
    if given.reset {
        if let Some(file) = preferences_file() {
            let _ = std::fs::remove_file(file);
        }
    }
    let interactive = !given.yes && std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let theme = ColorfulTheme::default();

    let name = match &given.name {
        Some(name) => name.clone(),
        None if interactive => Input::with_theme(&theme)
            .with_prompt("What is your project named?")
            .default("my-app".to_string())
            .interact_text()
            .map_err(ask_error)?,
        None => return Err("Usage: rustvel new <name>".into()),
    };

    let mut choices = Choices::recommended(&name);
    choices.git = have("git");
    let anything_given =
        given.frontend.is_some() || given.database.is_some() || given.ssr.is_some() || given.docker.is_some();

    if interactive && !anything_given {
        let mut options = vec![(
            "recommended",
            format!("Yes, use the recommended defaults: {}", Choices::recommended(&name).summary()),
        )];
        let previous = remembered(&name);
        if let Some(previous) = &previous {
            options.push(("previous", format!("No, reuse my previous settings: {}", previous.summary())));
        }
        options.push(("custom", "No, customize settings".to_string()));
        let labels: Vec<&str> = options.iter().map(|(_, l)| l.as_str()).collect();
        let at = Select::with_theme(&theme)
            .with_prompt("Would you like to use the recommended Rustvel defaults?")
            .items(&labels)
            .default(0)
            .interact()
            .map_err(ask_error)?;
        match options[at].0 {
            "previous" => choices = previous.unwrap_or(choices),
            "custom" => customize(&theme, &mut choices)?,
            _ => {}
        }
    } else {
        // Flags decide; whatever they leave out is the default.
        if let Some(frontend) = given.frontend {
            choices.frontend = frontend;
        }
        choices.ssr = given.ssr.unwrap_or(false);
        if let Some(database) = given.database {
            choices.database = database;
        }
        choices.docker = given.docker.unwrap_or(false);
    }

    if choices.ssr && choices.frontend != Frontend::React {
        choices.ssr = false;
    }
    choices.install =
        given.install.unwrap_or(choices.frontend.uses_node() && have(if cfg!(windows) { "npm.cmd" } else { "npm" }));
    if let Some(git) = given.git {
        choices.git = git;
    }
    choices.path = given.path;
    if interactive && !anything_given {
        save(&choices);
    }
    Ok(choices)
}

fn customize(theme: &ColorfulTheme, choices: &mut Choices) -> Result<(), String> {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Full,
        Api,
        Pages,
    }
    let kinds = [
        (Kind::Full, "Full stack (React or Vue, with the routes in Rust)".to_string()),
        (Kind::Api, "API only (backend: JSON and tokens, no pages)".to_string()),
        (Kind::Pages, "Server pages (templates, no JavaScript build)".to_string()),
    ];
    let kind = pick(theme, "Which type of app would you like?", &kinds, 0)?;
    let of = |list: &[Frontend]| -> Vec<(Frontend, String)> {
        list.iter().map(|f| (*f, f.describe().to_string())).collect()
    };
    choices.frontend = match kind {
        Kind::Full => pick(theme, "Which front end?", &of(&[Frontend::React, Frontend::Spa, Frontend::Vue]), 0)?,
        Kind::Pages => pick(theme, "Which kind of pages?", &of(&[Frontend::Live, Frontend::Plain]), 0)?,
        Kind::Api => Frontend::Api,
    };
    if choices.frontend == Frontend::React {
        choices.ssr = yes_no(theme, "Render pages on the server first (better for search engines)?", false)?;
    }
    let databases: Vec<(Database, String)> = Database::ALL.iter().map(|d| (*d, d.describe().to_string())).collect();
    choices.database = pick(theme, "Which database would you like?", &databases, 0)?;
    choices.docker = yes_no(theme, "Would you like Docker files for the app and its services?", false)?;
    choices.git = yes_no(theme, "Would you like to initialize a git repository?", choices.git)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn flags_become_choices() {
        let c =
            resolve(&args(&["shop", "--react", "--ssr", "--db", "postgres", "--docker", "--no-install", "--no-git"]))
                .unwrap();
        assert_eq!(
            (c.name.as_str(), c.frontend, c.ssr, c.database, c.docker, c.install, c.git),
            ("shop", Frontend::React, true, Database::Postgres, true, false, false)
        );
        let c = resolve(&args(&["shop", "--yes"])).unwrap();
        assert_eq!(
            (c.frontend, c.ssr, c.database, c.docker),
            (Frontend::React, false, Database::Sqlite, false),
            "the recommended defaults"
        );
        let c = resolve(&args(&["shop", "--api", "--yes"])).unwrap();
        assert_eq!((c.frontend, c.install, c.ssr), (Frontend::Api, false, false), "an API has no Node step");
        let c = resolve(&args(&["shop", "--plain", "--db", "mysql", "--path", "/src/rustvel"])).unwrap();
        assert_eq!(
            (c.frontend, c.database, c.install, c.path.as_deref()),
            (Frontend::Plain, Database::Mysql, false, Some("/src/rustvel"))
        );
    }

    #[test]
    fn mistakes_are_explained() {
        assert!(resolve(&args(&["shop", "--db", "oracle"])).unwrap_err().contains("sqlite, postgres or mysql"));
        assert!(resolve(&args(&["shop", "--vue", "--ssr"])).unwrap_err().contains("--react"));
        assert!(resolve(&args(&["shop", "--frobnicate"])).unwrap_err().contains("Unknown option"));
        assert!(resolve(&args(&["a", "b"])).unwrap_err().contains("one name"));
        assert!(resolve(&args(&["--yes"])).unwrap_err().contains("Usage"), "no name and nobody to ask");
    }

    #[test]
    fn remembers_the_last_answers() {
        let dir = std::env::temp_dir().join(format!("rustvel-prefs-{}", std::process::id()));
        std::env::set_var("RUSTVEL_CONFIG_DIR", &dir);
        assert!(remembered("x").is_none());
        let mut chosen = Choices::recommended("x");
        chosen.frontend = Frontend::Spa;
        chosen.database = Database::Mysql;
        chosen.docker = true;
        save(&chosen);
        let again = remembered("shop").unwrap();
        assert_eq!(
            (again.frontend, again.database, again.docker, again.name.as_str()),
            (Frontend::Spa, Database::Mysql, true, "shop")
        );
        assert!(chosen.summary().contains("MySQL") && chosen.summary().contains("Docker"));
        let _ = std::fs::remove_dir_all(dir);
        std::env::remove_var("RUSTVEL_CONFIG_DIR");
    }
}
