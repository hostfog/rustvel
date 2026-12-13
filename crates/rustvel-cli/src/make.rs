//! The `make:*` generators.

use std::fs;
use std::path::Path;

use crate::write;

pub(crate) fn run(root: &Path, command: &str, args: &[String]) -> Result<(), String> {
    let Some(name) = args.first().filter(|a| !a.starts_with('-')) else {
        return Err(format!("Usage: rustvel {command} <Name>"));
    };
    let has = |f: &str| args.iter().any(|a| a == f);
    match command {
        "make:controller" => controller(root, name, has("--resource") || has("-r")),
        "make:model" => {
            model(root, name)?;
            if has("--migration") || has("-m") {
                migration(root, &format!("create_{}_table", plural(&snake(name))))?;
            }
            Ok(())
        }
        "make:migration" => migration(root, name),
        "make:request" => request(root, name),
        "make:middleware" => middleware(root, name),
        "make:job" => job(root, name),
        "make:mail" => mail(root, name),
        "make:seeder" => seeder(root, name),
        "make:test" => test(root, name),
        "make:resource" => resource(root, name),
        "make:event" => event(root, name),
        "make:listener" => listener(root, name, args.iter().position(|a| a == "--event").and_then(|i| args.get(i + 1))),
        "make:policy" => policy(root, name),
        "make:notification" => notification(root, name),
        "make:command" => console_command(root, name),
        "make:factory" => factory(root, name),
        "make:component" => component(root, name),
        "make:rule" => rule(root, name),
        "make:observer" => observer(root, name),
        "make:channel" => channel(root, name),
        "make:enum" => enumeration(root, name),
        "make:exception" => exception(root, name),
        "make:view" => view_file(root, name),
        "make:config" => config_file(root, name),
        "make:cast" => cast(root, name),
        "make:scope" => scope(root, name),
        "make:trait" => trait_file(root, name),
        "make:class" => class(root, name),
        "make:feature" => feature(root, name),
        "make:live" => live(root, name),
        "make:page" => page(root, name),
        _ => Err(format!("Unknown generator `{command}`. Run `rustvel --help` for the list.")),
    }
}

/// `PostController` → `post_controller`.
pub(crate) fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 && !out.ends_with('_') {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out.replace(['-', ' '], "_")
}

/// `create_posts_table` → `CreatePostsTable`.
pub(crate) fn studly(name: &str) -> String {
    snake(name)
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect()
}

pub(crate) fn plural(word: &str) -> String {
    let (stem, last) = word
        .rsplit_once('_')
        .map(|(s, l)| (format!("{s}_"), l.to_string()))
        .unwrap_or((String::new(), word.to_string()));
    let p = if let Some((_, p)) = [("person", "people"), ("child", "children"), ("man", "men"), ("woman", "women")]
        .iter()
        .find(|(s, _)| *s == last)
    {
        p.to_string()
    } else if last.ends_with('y') && !["ay", "ey", "oy", "uy"].iter().any(|e| last.ends_with(e)) {
        format!("{}ies", &last[..last.len() - 1])
    } else if ["s", "x", "z", "ch", "sh"].iter().any(|e| last.ends_with(e)) {
        format!("{last}es")
    } else {
        format!("{last}s")
    };
    stem + &p
}

fn create(root: &Path, rel: &str, body: &str) -> Result<(), String> {
    let path = root.join(rel);
    if path.exists() {
        return Err(format!("{rel} already exists."));
    }
    write(&path, body)?;
    println!("  Created {rel}");
    Ok(())
}

/// Adds `line` to a `mod.rs` if it isn't there yet.
fn register(root: &Path, rel: &str, line: &str) -> Result<(), String> {
    let path = root.join(rel);
    let current = fs::read_to_string(&path).unwrap_or_default();
    if current.lines().any(|l| l.trim() == line.trim()) {
        return Ok(());
    }
    let mut next = current.trim_end().to_string();
    if !next.is_empty() {
        next.push('\n');
    }
    next.push_str(line);
    next.push('\n');
    write(&path, &next)
}

fn controller(root: &Path, name: &str, resource: bool) -> Result<(), String> {
    let base = studly(name.trim_end_matches("Controller"));
    let module = format!("{}_controller", snake(&base));
    let body = if resource {
        let ty = format!("{base}Controller");
        format!(
            r#"use rustvel::prelude::*;

/// Routes: `route::resource("/{path}", {ty})` in routes/web.rs.
pub struct {ty};

impl Controller for {ty} {{
    async fn index(&self, _req: Request) -> Result {{
        text("all {path}")
    }}

    async fn create(&self, _req: Request) -> Result {{
        text("a form for a new one")
    }}

    async fn store(&self, req: Request) -> Result {{
        let _data = req.validate_with(&[("name", "required|max:255")]).await?;
        redirect(route("{path}.index", ())).with("status", "Saved.")
    }}

    async fn show(&self, req: Request) -> Result {{
        text(format!("{param} {{}}", req.param("{param}").unwrap_or_default()))
    }}

    async fn edit(&self, req: Request) -> Result {{
        text(format!("edit {param} {{}}", req.param("{param}").unwrap_or_default()))
    }}

    async fn update(&self, req: Request) -> Result {{
        let id = req.param("{param}").unwrap_or_default().to_string();
        redirect(route("{path}.show", id.as_str())).with("status", "Updated.")
    }}

    async fn destroy(&self, _req: Request) -> Result {{
        redirect(route("{path}.index", ())).with("status", "Deleted.")
    }}
}}
"#,
            path = plural(&snake(&base)),
            param = snake(&base),
        )
    } else {
        "use rustvel::prelude::*;\n\npub async fn index() -> Result {\n    text(\"Hello\")\n}\n".to_string()
    };
    create(root, &format!("src/controllers/{module}.rs"), &body)?;
    register(root, "src/controllers/mod.rs", &format!("pub mod {module};"))?;
    if resource {
        register(root, "src/controllers/mod.rs", &format!("pub use {module}::{base}Controller;"))?;
    }
    Ok(())
}

fn model(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let module = snake(&ty);
    let body = format!(
        r#"use rustvel::prelude::*;

/// A row of the `{table}` table.
#[derive(Debug, Clone, Model, Serialize, Deserialize)]
pub struct {ty} {{
    pub id: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}}
"#,
        table = plural(&module)
    );
    create(root, &format!("src/models/{module}.rs"), &body)?;
    register(root, "src/models/mod.rs", &format!("mod {module};"))?;
    register(root, "src/models/mod.rs", &format!("pub use {module}::{ty};"))
}

fn migration(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let ty = studly(&module);
    let stamp = next_stamp(root);
    let table = module.strip_prefix("create_").and_then(|t| t.strip_suffix("_table"));
    let (param, up, down) = match table {
        Some(table) => (
            "s",
            format!("s.create(\"{table}\", |t| {{\n            t.id();\n            t.timestamps();\n        }});"),
            format!("s.drop_if_exists(\"{table}\");"),
        ),
        None => (
            "_s",
            "// _s.table(\"posts\", |t| { t.string(\"slug\", 200).nullable(); });".to_string(),
            "// _s.table(\"posts\", |t| t.drop_column(\"slug\"));".to_string(),
        ),
    };
    let body = format!(
        r#"use rustvel::prelude::*;

pub struct {ty};

impl Migration for {ty} {{
    fn name(&self) -> &'static str {{
        "{stamp}_{module}"
    }}

    fn up(&self, {param}: &mut Schema) {{
        {up}
    }}

    fn down(&self, {param}: &mut Schema) {{
        {down}
    }}
}}
"#
    );
    create(root, &format!("database/migrations/{module}.rs"), &body)?;

    // Add the module and list it in all().
    let path = root.join("database/migrations/mod.rs");
    let current = fs::read_to_string(&path).map_err(|e| format!("database/migrations/mod.rs: {e}"))?;
    let mut lines: Vec<String> = current.lines().map(str::to_string).collect();
    let after = lines.iter().rposition(|l| l.starts_with("mod ")).map_or(0, |i| i + 1);
    lines.insert(after, format!("mod {module};"));
    let with_mod = lines.join("\n") + "\n";
    let entry = format!("        Box::new({module}::{ty}),\n    ]");
    let updated = match with_mod.rfind("\n    ]") {
        Some(at) => format!("{}\n{entry}{}", &with_mod[..at], &with_mod[at + 6..]),
        None => with_mod,
    };
    write(&path, &updated)
}

/// `2026_11_30_192138`: now, or one second after the newest migration so names always sort in the order made.
fn next_stamp(root: &Path) -> String {
    let stamp = |t: &rustvel_core::time::DateTime| {
        format!("{:04}_{:02}_{:02}_{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
    };
    let mut at = rustvel_core::time::DateTime::now();
    let existing: Vec<String> = fs::read_dir(root.join("database/migrations"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| fs::read_to_string(e.path()).ok())
        .flat_map(|text| text.split('"').map(str::to_string).collect::<Vec<_>>())
        .filter(|part| part.len() > 17 && part.as_bytes()[4] == b'_' && part[..4].bytes().all(|b| b.is_ascii_digit()))
        .map(|part| part[..17].to_string())
        .collect();
    while existing.iter().any(|e| *e >= stamp(&at)) {
        at = at.add_seconds(1);
    }
    stamp(&at)
}

fn request(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r#"
#[derive(Deserialize, Validate)]
pub struct {ty} {{
    #[validate("required|max:255")]
    pub name: String,
}}
"#
    );
    let path = root.join("src/requests/mod.rs");
    let mut current = fs::read_to_string(&path).unwrap_or_else(|_| "use rustvel::prelude::*;\n".into());
    if current.contains(&format!("pub struct {ty} ")) {
        return Err(format!("{ty} already exists in src/requests/mod.rs."));
    }
    current.push_str(&body);
    write(&path, &current)?;
    println!("  Added {ty} to src/requests/mod.rs");
    Ok(())
}

fn middleware(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let body = format!(
        r#"use rustvel::prelude::*;

/// Add it to routes with `.middleware({module})` or `route::middleware({module}).group(...)`.
pub async fn {module}(req: HttpRequest, next: Next) -> Result {{
    // Check something here; `abort!(403)` stops the request.
    Ok(next.run(req).await)
}}
"#
    );
    create(root, &format!("src/middleware/{module}.rs"), &body)?;
    register(root, "src/middleware/mod.rs", &format!("mod {module};"))?;
    register(root, "src/middleware/mod.rs", &format!("pub use {module}::{module};"))
}

fn job(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let module = snake(&ty);
    let body = format!(
        r#"use rustvel::prelude::*;

/// Register at boot with `queue::register::<{ty}>()`, then `{ty} {{ .. }}.dispatch().await?`.
#[derive(Serialize, Deserialize)]
pub struct {ty} {{
    pub id: i64,
}}

impl Job for {ty} {{
    const NAME: &'static str = "{module}";

    async fn handle(self) -> JobResult {{
        Ok(())
    }}
}}
"#
    );
    create(root, &format!("src/jobs/{module}.rs"), &body)?;
    register(root, "src/jobs/mod.rs", &format!("mod {module};"))?;
    register(root, "src/jobs/mod.rs", &format!("pub use {module}::{ty};"))
}

fn mail(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let module = snake(&ty);
    let body = format!(
        r#"use rustvel::prelude::*;

/// `mail::to(&user.email).send(&{ty} {{ .. }}).await?`
pub struct {ty} {{
    pub name: String,
}}

impl Mailable for {ty} {{
    fn build(&self) -> Message {{
        Message::new().subject("{subject}").text(format!("Hi {{}}", self.name))
    }}
}}
"#,
        subject = snake(&ty).replace('_', " ")
    );
    let dir = root.join("src/mail");
    if dir.join("mod.rs").exists() && !dir.join(format!("{module}.rs")).exists() {
        create(root, &format!("src/mail/{module}.rs"), &body)?;
        register(root, "src/mail/mod.rs", &format!("mod {module};"))?;
        register(root, "src/mail/mod.rs", &format!("pub use {module}::{ty};"))
    } else {
        create(root, &format!("src/mail/{module}.rs"), &body)
    }
}

fn seeder(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let body = "use rustvel::prelude::*;\n\n/// Call from `database/seeders/mod.rs`: `MODULE::run().await?;`\npub async fn run() -> rustvel::db::Result<()> {\n    DB::table(\"users\").count().await?;\n    Ok(())\n}\n"
        .replace("MODULE", &module);
    create(root, &format!("database/seeders/{module}.rs"), &body)?;
    register(root, "database/seeders/mod.rs", &format!("pub mod {module};"))
}

fn resource(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let model = ty.trim_end_matches("Resource").to_string();
    let module = snake(&ty);
    let body = format!(
        r#"use rustvel::prelude::*;

use crate::models::{model};

/// What a {model} looks like in the API: `{ty}::make(&item)`, `::collection(&items)`, `::paginated(&page)`.
pub struct {ty};

impl Resource for {ty} {{
    type Item = {model};

    fn to_json(item: &{model}) -> Value {{
        json_value!({{ "id": item.id }})
    }}
}}
"#
    );
    let dir = root.join("src/resources");
    let first = !dir.join("mod.rs").exists();
    create(root, &format!("src/resources/{module}.rs"), &body)?;
    register(root, "src/resources/mod.rs", &format!("mod {module};"))?;
    register(root, "src/resources/mod.rs", &format!("pub use {module}::{ty};"))?;
    if first {
        add_module(root, "resources")?;
    }
    Ok(())
}

fn test(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let crate_name = fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("name = ").map(|n| n.trim_matches('"').to_string())))
        .unwrap_or_else(|| "app".into());
    let body = format!(
        r#"use rustvel::prelude::*;

#[tokio::test]
async fn home_page_loads() {{
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&{crate_name}::database::migrations::all()).await.unwrap();

    let mut app = TestClient::new({crate_name}::app());
    app.get("/").await.assert_ok();
}}
"#
    );
    create(root, &format!("tests/{module}.rs"), &body)
}

/// Writes `src/<dir>/<module>.rs`, adding it to `src/<dir>/mod.rs` (and the folder to `src/lib.rs` the first time).
fn in_module(root: &Path, dir: &str, module: &str, export: &str, body: &str) -> Result<(), String> {
    let first = !root.join(format!("src/{dir}/mod.rs")).exists();
    create(root, &format!("src/{dir}/{module}.rs"), body)?;
    register(root, &format!("src/{dir}/mod.rs"), &format!("mod {module};"))?;
    register(root, &format!("src/{dir}/mod.rs"), &format!("pub use {module}::{export};"))?;
    if first {
        add_module(root, dir)?;
    }
    Ok(())
}

/// Adds `pub mod <name>;` to src/lib.rs, in order among the others.
fn add_module(root: &Path, name: &str) -> Result<(), String> {
    let path = root.join("src/lib.rs");
    let current = fs::read_to_string(&path).map_err(|e| format!("couldn't read src/lib.rs: {e}"))?;
    let line = format!("pub mod {name};");
    if current.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    let mut lines: Vec<&str> = current.lines().collect();
    let modules: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].starts_with("pub mod ") && (i == 0 || !lines[i - 1].starts_with("#[path")))
        .collect();
    let at = modules.iter().find(|&&i| lines[i] > line.as_str()).copied().or(modules.last().map(|i| i + 1));
    match at {
        Some(at) => lines.insert(at, &line),
        None => lines.push(&line),
    }
    write(&path, &(lines.join("\n") + "\n"))?;
    println!("  Added `{line}` to src/lib.rs.");
    Ok(())
}

fn event(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r#"/// Dispatch with `event::dispatch({ty} {{ .. }}).await`; listen at boot with `event::listen(|e: {ty}| ..)`.
#[derive(Debug, Clone)]
pub struct {ty} {{
    pub id: i64,
}}
"#
    );
    in_module(root, "events", &snake(&ty), &ty, &body)
}

fn listener(root: &Path, name: &str, event: Option<&String>) -> Result<(), String> {
    let module = snake(name);
    let event = event.map(|e| studly(e)).unwrap_or_else(|| "SomethingHappened".into());
    let body = format!(
        r#"use rustvel::prelude::*;

use crate::events::{event};

/// Add at boot: `event::listen({module});`
pub async fn {module}(event: {event}) -> JobResult {{
    log::info!("{event} #{{}}", event.id);
    Ok(())
}}
"#
    );
    in_module(root, "listeners", &module, &module, &body)
}

fn policy(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let model = ty.trim_end_matches("Policy").to_string();
    let ty = format!("{model}Policy");
    let body = format!(
        r#"use rustvel::prelude::*;

use crate::models::{model};

/// Register at boot: `gate::policy::<{model}, _>({ty});`. Then `gate::authorize("update", &{var}).await?` in
/// handlers and `@can("update-{kebab}", {var})` in views. Anything not allowed here is denied.
pub struct {ty};

impl Policy<{model}> for {ty} {{
    async fn view_any(&self, _user: Option<i64>) -> bool {{
        true
    }}

    async fn view(&self, _user: Option<i64>, _{var}: &{model}) -> bool {{
        true
    }}

    async fn create(&self, user: Option<i64>) -> bool {{
        user.is_some()
    }}

    async fn update(&self, user: Option<i64>, _{var}: &{model}) -> bool {{
        // Usually the owner only: `user == Some({var}.user_id)`
        user.is_some()
    }}

    async fn delete(&self, user: Option<i64>, _{var}: &{model}) -> bool {{
        user.is_some()
    }}
}}
"#,
        var = snake(&model),
        kebab = snake(&model).replace('_', "-"),
    );
    in_module(root, "policies", &snake(&ty), &ty, &body)
}

fn notification(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r##"use rustvel::prelude::*;
use rustvel::mail::{{Channel, Notification}};

/// `mail::notify(&user, &{ty} {{ .. }}).await?`
pub struct {ty} {{
    pub id: i64,
}}

impl Notification for {ty} {{
    fn via(&self) -> Vec<Channel> {{
        vec![Channel::Mail, Channel::Database]
    }}

    fn to_mail(&self) -> Option<Message> {{
        Some(Message::new().subject("{subject}").markdown(&format!("# {subject}

Reference {{}}.", self.id)))
    }}

    fn to_database(&self) -> Option<Value> {{
        Some(json_value!({{ "id": self.id }}))
    }}
}}
"##,
        subject = {
            let words = snake(&ty).replace('_', " ");
            let mut c = words.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        }
    );
    in_module(root, "notifications", &snake(&ty), &ty, &body)
}

fn console_command(root: &Path, name: &str) -> Result<(), String> {
    let command = name.replace('_', "-").to_lowercase();
    let module = snake(&name.replace([':', '-'], "_"));
    let body = format!(
        r#"/// `cargo run -- {command}`. Add it in src/lib.rs:
/// `.command("{command}", "What it does", commands::{module})`
pub async fn {module}(args: Vec<String>) -> std::io::Result<()> {{
    println!("  {command} ran with {{args:?}}");
    Ok(())
}}
"#
    );
    in_module(root, "commands", &module, &module, &body)
}

fn factory(root: &Path, name: &str) -> Result<(), String> {
    let model = studly(name.trim_end_matches("Factory"));
    let module = format!("{}_factory", snake(&model));
    let body = format!(
        r#"use rustvel::prelude::*;

use crate::models::{model};

/// `factory::<{model}>().count(10).create().await?`
impl Factory for {model} {{
    fn definition() -> Value {{
        json_value!({{
            "name": fake::name(),
        }})
    }}
}}
"#
    );
    let first = !root.join("database/factories/mod.rs").exists();
    create(root, &format!("database/factories/{module}.rs"), &body)?;
    register(root, "database/factories/mod.rs", &format!("mod {module};"))?;
    if first {
        register(root, "database/mod.rs", "pub mod factories;")?;
    }
    Ok(())
}

fn component(root: &Path, name: &str) -> Result<(), String> {
    let file = snake(name).replace('_', "-");
    let body = format!(
        r#"{{# <x-{file} title="Hello">Content</x-{file}> #}}
<div class="{file}" {{{{ attributes }}}}>
  {{% if title %}}<h3>{{{{ title }}}}</h3>{{% endif %}}
  {{{{ slot }}}}
</div>
"#
    );
    create(root, &format!("views/components/{file}.html"), &body)
}

fn rule(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let body = format!(
        r#"use rustvel::prelude::*;

/// Register at boot: `validate::rule("{module}", rules::{module});`, then use `"required|{module}"`.
pub fn {module}(value: &Value, _args: &[String], _data: &Map<String, Value>) -> std::result::Result<(), String> {{
    let text = value.as_str().unwrap_or_default();
    if text.is_empty() {{
        return Err("The :attribute is not valid.".into());
    }}
    Ok(())
}}
"#
    );
    in_module(root, "rules", &module, &module, &body)
}

fn observer(root: &Path, name: &str) -> Result<(), String> {
    let model = studly(name.trim_end_matches("Observer"));
    let body = format!(
        r#"use rustvel::prelude::*;

use crate::models::{model};

/// Model events for {model}.
impl rustvel::db::Events for {model} {{
    fn creating(attributes: &mut Map<String, Value>) {{
        let _ = attributes;
    }}

    async fn created(&self) -> rustvel::db::Result<()> {{
        log::info!("{model} #{{}} created", self.id);
        Ok(())
    }}
}}
"#
    );
    let module = format!("{}_observer", snake(&model));
    claim_events(root, &model)?;
    let first = !root.join("src/observers/mod.rs").exists();
    create(root, &format!("src/observers/{module}.rs"), &body)?;
    register(root, "src/observers/mod.rs", &format!("mod {module};"))?;
    if first {
        add_module(root, "observers")?;
    }
    Ok(())
}

/// Adds `events` to the model's `#[model(...)]`, so the derive leaves the events to the observer.
fn claim_events(root: &Path, model: &str) -> Result<(), String> {
    let path = root.join(format!("src/models/{}.rs", snake(model)));
    let Ok(code) = fs::read_to_string(&path) else {
        println!("  Add `events` to {model}'s #[model(...)] so the derive leaves the events to the observer.");
        return Ok(());
    };
    if code.contains("events") {
        return Ok(());
    }
    let code = if code.contains("#[model(") {
        code.replacen("#[model(", "#[model(events, ", 1)
    } else {
        code.replacen(&format!("pub struct {model} "), &format!("#[model(events)]\npub struct {model} "), 1)
    };
    write(&path, &code)?;
    println!("  Added `events` to {model}'s #[model(...)].");
    Ok(())
}

fn channel(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name.trim_end_matches("Channel"));
    let body = format!(
        r#"use rustvel::prelude::*;

/// Who may listen on `private-{module}.{{id}}`. Call `channels::{module}()` at boot.
pub fn {module}() {{
    broadcast::channel("{module}.{{id}}", |user, params| {{
        user.is_some() && params.get("id").is_some()
    }});
}}
"#
    );
    in_module(root, "channels", &module, &module, &body)
}

fn enumeration(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r#"use rustvel::prelude::*;

/// Stored as text: `"draft"`, `"published"`. Use it as a model field's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum {ty} {{
    #[default]
    Draft,
    Published,
}}

impl {ty} {{
    pub fn label(self) -> &'static str {{
        match self {{
            Self::Draft => "Draft",
            Self::Published => "Published",
        }}
    }}
}}
"#
    );
    in_module(root, "enums", &snake(&ty), &ty, &body)
}

fn exception(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r#"use rustvel::prelude::*;

/// An error of your own. With `?` it's logged and the visitor gets a 500; use `.response()` to answer with its
/// own status and message instead: `return Err({ty} {{ .. }}.response());`
#[derive(Debug)]
pub struct {ty} {{
    pub message: String,
}}

impl {ty} {{
    pub fn response(self) -> Error {{
        Error::new(422, self.message)
    }}
}}

impl std::fmt::Display for {ty} {{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{
        f.write_str(&self.message)
    }}
}}

impl std::error::Error for {ty} {{}}
"#
    );
    in_module(root, "exceptions", &snake(&ty), &ty, &body)
}

fn view_file(root: &Path, name: &str) -> Result<(), String> {
    let file = format!("views/{}.html", name.replace('.', "/"));
    create(root, &file, "@extends('layouts.app')\n\n@section('content')\n<h1>{{ title }}</h1>\n@endsection\n")
}

fn config_file(root: &Path, name: &str) -> Result<(), String> {
    let file = snake(name);
    create(
        root,
        &format!("config/{file}.toml"),
        &format!("# Read with config::<String>(\"{file}.key\").\nkey = \"${{{}_KEY:}}\"\n", file.to_uppercase()),
    )
}

fn cast(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let body = format!(
        r#"//! Use on a model field: `#[serde(with = "crate::casts::{module}")]`.

use serde::{{Deserialize, Deserializer, Serializer}};

/// Stored as lowercase text, read back as is.
pub fn serialize<S: Serializer>(value: &str, s: S) -> Result<S::Ok, S::Error> {{
    s.serialize_str(&value.to_lowercase())
}}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {{
    String::deserialize(d)
}}
"#
    );
    let first = !root.join("src/casts/mod.rs").exists();
    create(root, &format!("src/casts/{module}.rs"), &body)?;
    register(root, "src/casts/mod.rs", &format!("pub mod {module};"))?;
    if first {
        add_module(root, "casts")?;
    }
    Ok(())
}

fn scope(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let body = format!(
        r#"use rustvel::prelude::*;

/// `Post::query().scope(scopes::{module}).get().await?`
pub fn {module}<T: serde::de::DeserializeOwned>(query: Query<T>) -> Query<T> {{
    query.where_("active", true)
}}
"#
    );
    in_module(root, "scopes", &module, &module, &body)
}

fn trait_file(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r#"/// Shared behaviour: `impl {ty} for Post {{}}`.
pub trait {ty} {{
    fn describe(&self) -> String {{
        std::any::type_name::<Self>().rsplit("::").next().unwrap_or_default().to_string()
    }}
}}
"#
    );
    in_module(root, "traits", &snake(&ty), &ty, &body)
}

fn class(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let body = format!(
        r#"#[derive(Debug, Clone, Default)]
pub struct {ty} {{}}

impl {ty} {{
    pub fn new() -> Self {{
        Self::default()
    }}
}}
"#
    );
    in_module(root, "support", &snake(&ty), &ty, &body)
}

fn feature(root: &Path, name: &str) -> Result<(), String> {
    let module = snake(name);
    let flag = module.replace('_', "-");
    let body = format!(
        r#"use rustvel::prelude::*;

/// The `{flag}` flag. Call `features::{module}()` at boot; check with `feature::active("{flag}")`.
pub fn {module}() {{
    feature::define("{flag}", |user| async move {{ user.is_some() }});
}}
"#
    );
    in_module(root, "features", &module, &module, &body)
}

fn live(root: &Path, name: &str) -> Result<(), String> {
    let ty = studly(name);
    let file = snake(&ty).replace('_', "-");
    let body = format!(
        r#"use rustvel::prelude::*;

/// Put it in a view with `{{{{ live("{file}") }}}}`, and register it at boot: `live::register::<{ty}>();`.
#[derive(Default, Serialize, Deserialize)]
pub struct {ty} {{
    pub count: i64,
}}

impl live::Component for {ty} {{
    const NAME: &'static str = "{file}";
    const VIEW: &'static str = "live/{file}";

    async fn action(&mut self, name: &str, _args: Value) -> Result<()> {{
        match name {{
            "increment" => self.count += 1,
            "decrement" => self.count -= 1,
            _ => {{}}
        }}
        Ok(())
    }}
}}
"#
    );
    in_module(root, "live", &snake(&ty), &ty, &body)?;
    create(
        root,
        &format!("views/live/{file}.html"),
        "<div>\n  <button live:click=\"decrement\">-</button>\n  <span>{{ count }}</span>\n  <button live:click=\"increment\">+</button>\n</div>\n",
    )
}

fn page(root: &Path, name: &str) -> Result<(), String> {
    let path = name.replace('.', "/");
    let ty = studly(path.rsplit('/').next().unwrap_or(&path));
    // Pages are Inertia's; an SPA app has a tsconfig too but no Inertia, and the page would break its build.
    let package = fs::read_to_string(root.join("package.json")).unwrap_or_default();
    if package.contains("\"react\"") && !package.contains("@inertiajs/react") {
        return Err("make:page writes Inertia pages, and this app doesn't use Inertia.".into());
    }
    let (ext, body) = if pages_are_vue(root) {
        ("vue", "<script setup>\ndefineProps({ title: String });\n</script>\n\n<template>\n  <h1>{{ title }}</h1>\n</template>\n".to_string())
    } else if root.join("tsconfig.json").exists() {
        (
            "tsx",
            format!(
                "import {{ Head }} from \"@inertiajs/react\";\n\nimport AppLayout from \"@/layouts/app-layout\";\n\nexport default function {ty}() {{\n  return (\n    <AppLayout title=\"{ty}\">\n      <Head title=\"{ty}\" />\n      <p>{ty}</p>\n    </AppLayout>\n  );\n}}\n"
            ),
        )
    } else {
        ("jsx", format!("export default function {ty}({{ title }}) {{\n  return <h1>{{title}}</h1>;\n}}\n"))
    };
    create(root, &format!("resources/js/Pages/{path}.{ext}"), &body)
}

fn pages_are_vue(root: &Path) -> bool {
    root.join("resources/js/app.js").exists()
        && fs::read_to_string(root.join("resources/js/app.js")).is_ok_and(|s| s.contains("@inertiajs/vue3"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases() {
        assert_eq!(snake("PostController"), "post_controller");
        assert_eq!(snake("create_posts_table"), "create_posts_table");
        assert_eq!(studly("create_posts_table"), "CreatePostsTable");
        assert_eq!(studly("blog-post"), "BlogPost");
        assert_eq!(plural("category"), "categories");
        assert_eq!(plural("blog_post"), "blog_posts");
    }
}
