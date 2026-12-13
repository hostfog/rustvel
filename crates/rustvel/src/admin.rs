//! A small admin panel: list, search, create, edit and delete rows of your tables, at `/admin`.
//!
//! ```ignore
//! use rustvel::admin::{Field, Panel, Resource};
//!
//! App::new().web(routes::web).admin(
//!     Panel::new()
//!         .resource(
//!             Resource::new("posts", "Posts")
//!                 .field(Field::text("title").rules("required|max:200").searchable())
//!                 .field(Field::textarea("body").hide_from_index())
//!                 .field(Field::boolean("published"))
//!                 .field(Field::belongs_to("user_id", "users", "email").label("Author"))
//!                 .timestamps(),
//!         )
//!         .resource(Resource::new("users", "Users").field(Field::email("email").rules("required|email").searchable())),
//! )
//! ```
//!
//! Who may use it: a gate named `view-admin`. Without one it opens only in the `local` environment.
//!
//! Lists can also have filters, bulk delete, CSV export and actions of your own, and the home page metrics:
//!
//! ```ignore
//! Resource::new("posts", "Posts")
//!     .filter(Filter::select("status", &[("draft", "Draft"), ("live", "Live")]))
//!     .action("Publish", |ids| async move {
//!         DB::table("posts").where_in("id", ids).update(json!({ "status": "live" })).await?;
//!         Ok("Published.".into())
//!     })
//!
//! Panel::new().metric("Users", || async { Ok(DB::table("users").count().await?.to_string()) })
//! ```

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use rustvel_db::table;
use rustvel_http::{response, session, Error, Request, ResponseExt};
use rustvel_routing::route;
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Email,
    Number,
    Textarea,
    Boolean,
    Password,
    Date,
    DateTime,
    Select,
    BelongsTo,
    Image,
}

/// One column on the forms and the list.
#[derive(Debug, Clone)]
pub struct Field {
    column: String,
    label: String,
    kind: Kind,
    rules: String,
    options: Vec<(String, String)>,
    related: Option<(String, String)>,
    disk: String,
    searchable: bool,
    on_index: bool,
}

impl Field {
    fn new(column: &str, kind: Kind) -> Self {
        let mut label = column.trim_end_matches("_id").replace('_', " ");
        if let Some(first) = label.get(..1) {
            label = first.to_uppercase() + &label[1..];
        }
        Self {
            column: column.to_string(),
            label,
            kind,
            rules: "nullable".into(),
            options: Vec::new(),
            related: None,
            disk: "public".into(),
            searchable: false,
            on_index: !matches!(kind, Kind::Textarea | Kind::Password),
        }
    }

    pub fn text(column: &str) -> Self {
        Self::new(column, Kind::Text)
    }

    pub fn email(column: &str) -> Self {
        Self::new(column, Kind::Email)
    }

    pub fn number(column: &str) -> Self {
        Self::new(column, Kind::Number)
    }

    pub fn textarea(column: &str) -> Self {
        Self::new(column, Kind::Textarea)
    }

    pub fn boolean(column: &str) -> Self {
        Self::new(column, Kind::Boolean)
    }

    /// Hashed when saved; left blank on the edit form, a blank value keeps the old one.
    pub fn password(column: &str) -> Self {
        Self::new(column, Kind::Password)
    }

    pub fn date(column: &str) -> Self {
        Self::new(column, Kind::Date)
    }

    pub fn datetime(column: &str) -> Self {
        Self::new(column, Kind::DateTime)
    }

    /// A dropdown: `Field::select("status", &[("draft", "Draft"), ("live", "Live")])`.
    pub fn select(column: &str, options: &[(&str, &str)]) -> Self {
        let mut field = Self::new(column, Kind::Select);
        field.options = options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect();
        field
    }

    /// A dropdown of rows from another table, shown by `display_column`.
    pub fn belongs_to(column: &str, related_table: &str, display_column: &str) -> Self {
        let mut field = Self::new(column, Kind::BelongsTo);
        field.related = Some((related_table.to_string(), display_column.to_string()));
        field
    }

    /// An uploaded image, stored on a disk (`public` by default) with its path in the column.
    pub fn image(column: &str) -> Self {
        Self::new(column, Kind::Image)
    }

    /// The disk an image goes to.
    pub fn disk(mut self, disk: &str) -> Self {
        self.disk = disk.to_string();
        self
    }

    pub fn label(mut self, label: &str) -> Self {
        self.label = label.to_string();
        self
    }

    /// Validation rules, as everywhere else: `"required|max:200"`.
    pub fn rules(mut self, rules: &str) -> Self {
        self.rules = rules.to_string();
        self
    }

    pub fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }

    pub fn hide_from_index(mut self) -> Self {
        self.on_index = false;
        self
    }
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = rustvel_http::Result<T>> + Send>>;
type ActionFn = Arc<dyn Fn(Vec<i64>) -> BoxFuture<String> + Send + Sync>;
type MetricFn = Arc<dyn Fn() -> BoxFuture<String> + Send + Sync>;

/// A dropdown above the list that narrows it to rows where `column` equals the chosen value.
#[derive(Debug, Clone)]
pub struct Filter {
    column: String,
    label: String,
    options: Vec<(String, String)>,
}

impl Filter {
    pub fn select(column: &str, options: &[(&str, &str)]) -> Self {
        Self {
            column: column.to_string(),
            label: Field::new(column, Kind::Select).label,
            options: options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect(),
        }
    }

    /// Yes/no, for a boolean column.
    pub fn boolean(column: &str) -> Self {
        Self::select(column, &[("1", "Yes"), ("0", "No")])
    }

    pub fn label(mut self, label: &str) -> Self {
        self.label = label.to_string();
        self
    }
}

/// One table in the panel.
#[derive(Clone)]
pub struct Resource {
    table: String,
    label: String,
    fields: Vec<Field>,
    filters: Vec<Filter>,
    actions: Vec<(String, ActionFn)>,
    timestamps: bool,
    per_page: u64,
}

impl Resource {
    pub fn new(table: &str, label: &str) -> Self {
        Self {
            table: table.to_string(),
            label: label.to_string(),
            fields: Vec::new(),
            filters: Vec::new(),
            actions: Vec::new(),
            timestamps: false,
            per_page: 20,
        }
    }

    pub fn filter(mut self, filter: Filter) -> Self {
        self.filters.push(filter);
        self
    }

    /// Something to do with the selected rows. It returns the message shown afterwards.
    pub fn action<F, Fut>(mut self, name: &str, run: F) -> Self
    where
        F: Fn(Vec<i64>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = rustvel_http::Result<String>> + Send + 'static,
    {
        let run: ActionFn = Arc::new(move |ids| Box::pin(run(ids)));
        self.actions.push((name.to_string(), run));
        self
    }

    pub fn field(mut self, field: Field) -> Self {
        self.fields.push(field);
        self
    }

    /// Fills `created_at` and `updated_at`.
    pub fn timestamps(mut self) -> Self {
        self.timestamps = true;
        self
    }

    pub fn per_page(mut self, per_page: u64) -> Self {
        self.per_page = per_page.max(1);
        self
    }
}

#[derive(Clone, Default)]
pub struct Panel {
    title: String,
    resources: Vec<Resource>,
    metrics: Vec<(String, MetricFn)>,
}

impl Panel {
    pub fn new() -> Self {
        Self { title: "Admin".into(), resources: Vec::new(), metrics: Vec::new() }
    }

    /// A number on the home page: `.metric("Orders today", || async { ... })`.
    pub fn metric<F, Fut>(mut self, label: &str, value: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = rustvel_http::Result<String>> + Send + 'static,
    {
        let value: MetricFn = Arc::new(move || Box::pin(value()));
        self.metrics.push((label.to_string(), value));
        self
    }

    pub fn title(mut self, title: &str) -> Self {
        self.title = title.to_string();
        self
    }

    pub fn resource(mut self, resource: Resource) -> Self {
        self.resources.push(resource);
        self
    }
}

static PANEL: OnceLock<Panel> = OnceLock::new();

pub(crate) fn install(panel: Panel) {
    let _ = PANEL.set(panel);
}

fn panel() -> &'static Panel {
    PANEL.get_or_init(Panel::new)
}

fn resource(req: &Request) -> Result<&'static Resource, Error> {
    let slug = req.param("resource").unwrap_or("");
    panel().resources.iter().find(|r| r.table == slug).ok_or_else(|| Error::status(404))
}

fn id(req: &Request) -> Result<i64, Error> {
    req.param("id").and_then(|id| id.parse().ok()).ok_or_else(|| Error::status(404))
}

async fn allowed() -> Result<(), Error> {
    let ok = if crate::gate::has("view-admin") {
        crate::gate::allows("view-admin", ()).await
    } else {
        rustvel_core::config::get_or("app.env", "local".to_string()) == "local"
    };
    crate::gate::ensure(ok)
}

pub(crate) fn routes() {
    route::prefix("/admin").group(|| {
        route::get("/", home).name("admin.home");
        route::get("/{resource}", index).name("admin.index");
        route::get("/{resource}/export", export).name("admin.export");
        route::post("/{resource}/bulk", bulk).name("admin.bulk");
        route::get("/{resource}/create", create).name("admin.create");
        route::post("/{resource}", store).name("admin.store");
        route::get("/{resource}/{id}/edit", edit).name("admin.edit");
        route::put("/{resource}/{id}", update).name("admin.update");
        route::delete("/{resource}/{id}", destroy).name("admin.destroy");
    });
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A value for a link's query string: percent-encoded, which also makes it safe inside an HTML attribute.
fn url_part(value: &str) -> String {
    rustvel_storage::aws_encode(value, false)
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn layout(title: &str, body: &str) -> rustvel_http::Result {
    let nav: String = panel()
        .resources
        .iter()
        .map(|r| format!(r#"<a href="/admin/{}">{}</a>"#, esc(&r.table), esc(&r.label)))
        .collect();
    let status = session::session()
        .get::<String>("status")
        .map(|s| format!(r#"<p class="status">{}</p>"#, esc(&s)))
        .unwrap_or_default();
    response::html(format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · {panel}</title>
<style>
:root {{ --bg:#f6f6f7; --card:#fff; --text:#18181b; --muted:#71717a; --line:#e4e4e7; --accent:#e8590c; --bad:#dc2626 }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#111113; --card:#1b1b1f; --text:#ececef; --muted:#9b9ba4; --line:#2c2c31 }} }}
* {{ box-sizing:border-box }} body {{ margin:0; display:flex; min-height:100vh; background:var(--bg); color:var(--text); font:14px/1.5 system-ui,sans-serif }}
aside {{ width:210px; flex:none; background:var(--card); border-right:1px solid var(--line); padding:16px }}
aside b {{ display:block; margin-bottom:14px; color:var(--accent) }} aside a {{ display:block; padding:6px 8px; border-radius:6px; color:var(--text); text-decoration:none }}
aside a:hover {{ background:var(--bg) }}
main {{ flex:1; padding:24px; min-width:0 }} h1 {{ font-size:20px; margin:0 0 16px }}
.top {{ display:flex; gap:8px; align-items:center; justify-content:space-between; margin-bottom:14px; flex-wrap:wrap }}
table {{ width:100%; border-collapse:collapse; background:var(--card); border:1px solid var(--line); border-radius:8px; overflow:hidden }}
th,td {{ text-align:left; padding:9px 12px; border-bottom:1px solid var(--line) }} th {{ font-size:12px; color:var(--muted); font-weight:500 }} th a {{ color:inherit }}
input,select,textarea {{ width:100%; padding:8px 10px; border:1px solid var(--line); border-radius:6px; background:var(--card); color:var(--text); font:inherit }}
input[type=checkbox] {{ width:auto }} textarea {{ min-height:140px }}
form.card {{ background:var(--card); border:1px solid var(--line); border-radius:8px; padding:20px; max-width:640px }}
label {{ display:block; font-weight:500; margin:12px 0 4px }} .error {{ color:var(--bad); font-size:13px; margin:4px 0 0 }}
.button,button {{ display:inline-block; background:var(--accent); color:#fff; border:0; border-radius:6px; padding:8px 14px; text-decoration:none; cursor:pointer; font:inherit }}
.link {{ background:none; color:var(--bad); padding:0 }} .muted {{ color:var(--muted) }} .status {{ background:#dcfce7; color:#166534; padding:8px 12px; border-radius:6px }}
.pages {{ margin-top:12px; display:flex; gap:10px; align-items:center }} .inline {{ display:inline }}
.metrics {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(170px,1fr)); gap:12px; margin-bottom:18px }}
.metric {{ background:var(--card); border:1px solid var(--line); border-radius:8px; padding:14px 16px }} .metric small {{ color:var(--muted); display:block }} .metric strong {{ font-size:22px }}
.bulk {{ display:flex; gap:8px; align-items:center; margin:10px 0 }} .bulk select, .filters select {{ width:auto }} .filters {{ display:flex; gap:8px }}
img.thumb {{ height:36px; border-radius:4px; vertical-align:middle }}
@media (max-width:700px) {{ body {{ display:block }} aside {{ width:auto; border-right:0; border-bottom:1px solid var(--line) }} aside a {{ display:inline-block }} }}
</style></head>
<body><aside><b>{panel}</b>{nav}</aside><main>{status}{body}</main></body></html>"#,
        title = esc(title),
        panel = esc(&panel().title),
    ))
}

async fn home() -> rustvel_http::Result {
    allowed().await?;
    let mut rows = String::new();
    for r in &panel().resources {
        let count = table(&r.table).count().await.unwrap_or(0);
        rows.push_str(&format!(
            r#"<tr><td><a href="/admin/{t}">{l}</a></td><td>{count}</td></tr>"#,
            t = esc(&r.table),
            l = esc(&r.label)
        ));
    }
    let mut metrics = String::new();
    for (label, value) in &panel().metrics {
        let value = value().await.unwrap_or_else(|err| format!("error: {err}"));
        metrics.push_str(&format!(
            r#"<div class="metric"><small>{}</small><strong>{}</strong></div>"#,
            esc(label),
            esc(&value)
        ));
    }
    let metrics = if metrics.is_empty() { metrics } else { format!(r#"<div class="metrics">{metrics}</div>"#) };
    layout(
        "Dashboard",
        &format!("<h1>Dashboard</h1>{metrics}<table><tr><th>Resource</th><th>Rows</th></tr>{rows}</table>"),
    )
}

/// The value as the list shows it.
async fn shown(field: &Field, value: &Value) -> String {
    match field.kind {
        Kind::Boolean => if matches!(value, Value::Bool(true)) || value.as_i64() == Some(1) { "✓" } else { "—" }.into(),
        Kind::Select => {
            let v = text_of(value);
            field.options.iter().find(|(k, _)| *k == v).map(|(_, l)| l.clone()).unwrap_or(v)
        }
        Kind::Image => {
            let path = text_of(value);
            match rustvel_storage::disk(&field.disk).url(&path).filter(|_| !path.is_empty()) {
                // Marked so the list draws an <img> instead of text.
                Some(url) => format!("\u{1}{url}"),
                None => String::new(),
            }
        }
        Kind::BelongsTo => {
            let (related, display) = field.related.clone().unwrap_or_default();
            match table(&related).where_("id", value.clone()).value(&display).await {
                Ok(Some(found)) => text_of(&found),
                _ => text_of(value),
            }
        }
        _ => {
            let text = text_of(value);
            if text.chars().count() > 80 {
                text.chars().take(80).collect::<String>() + "…"
            } else {
                text
            }
        }
    }
}

async fn index(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let search = req.query("search").unwrap_or_default();
    let page: u64 = req.query("page").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    let sort = req
        .query("sort")
        .filter(|s| s == "id" || r.fields.iter().any(|f| f.column == *s && f.on_index))
        .unwrap_or_else(|| "id".into());
    let direction = if req.query("direction").as_deref() == Some("asc") { "asc" } else { "desc" };

    let searchable: Vec<&Field> = r.fields.iter().filter(|f| f.searchable).collect();
    let chosen: Vec<(String, String)> = r
        .filters
        .iter()
        .filter_map(|f| {
            req.query(&format!("filter_{}", f.column)).filter(|v| !v.is_empty()).map(|v| (f.column.clone(), v))
        })
        .collect();
    let query = || {
        let mut q = table(&r.table);
        for (column, value) in &chosen {
            q = q.where_(column, value.clone());
        }
        if !search.is_empty() && !searchable.is_empty() {
            let pattern = format!("%{}%", search.replace(['%', '_'], ""));
            q = q.where_group(|mut g| {
                for (i, f) in searchable.iter().enumerate() {
                    g = if i == 0 {
                        g.where_op(&f.column, "like", &pattern)
                    } else {
                        g.or_where_op(&f.column, "like", &pattern)
                    };
                }
                g
            });
        }
        q
    };
    let total = query().count().await? as u64;
    let rows = query().order_by(&sort, direction).for_page(page, r.per_page).get().await?;
    let last = total.div_ceil(r.per_page).max(1);

    let columns: Vec<&Field> = r.fields.iter().filter(|f| f.on_index).collect();
    let link = |column: &str, label: &str| {
        let next = if sort == column && direction == "desc" { "asc" } else { "desc" };
        format!(r#"<th><a href="?sort={column}&direction={next}&search={}">{}</a></th>"#, url_part(&search), esc(label))
    };
    let mut head = link("id", "#");
    for f in &columns {
        head.push_str(&link(&f.column, &f.label));
    }
    let token = session::csrf_token();
    let mut body = String::new();
    for row in &rows {
        let id = text_of(&row["id"]);
        let mut cells = format!(
            r#"<td><input type="checkbox" name="ids[]" value="{id}" form="bulk" aria-label="Select #{id}"></td><td>{}</td>"#,
            esc(&id)
        );
        for f in &columns {
            let value = shown(f, &row[&f.column]).await;
            let cell = match value.strip_prefix('\u{1}') {
                Some(url) => format!(r#"<img class="thumb" src="{}" alt="">"#, esc(url)),
                None => esc(&value),
            };
            cells.push_str(&format!("<td>{cell}</td>"));
        }
        body.push_str(&format!(
            r#"<tr>{cells}<td style="white-space:nowrap"><a href="/admin/{t}/{id}/edit">Edit</a> ·
            <form class="inline" method="post" action="/admin/{t}/{id}" onsubmit="return confirm('Delete #{id}?')">
            <input type="hidden" name="_token" value="{token}"><input type="hidden" name="_method" value="DELETE">
            <button class="link">Delete</button></form></td></tr>"#,
            t = esc(&r.table),
        ));
    }
    if rows.is_empty() {
        body = format!(r#"<tr><td colspan="{}" class="muted">Nothing here yet.</td></tr>"#, columns.len() + 3);
    }
    let filters: String = r
        .filters
        .iter()
        .map(|f| {
            let current = chosen.iter().find(|(c, _)| *c == f.column).map(|(_, v)| v.as_str()).unwrap_or("");
            let options: String = f
                .options
                .iter()
                .map(|(v, l)| format!(r#"<option value="{}"{}>{}</option>"#, esc(v), if v == current { " selected" } else { "" }, esc(l)))
                .collect();
            format!(
                r#"<select name="filter_{c}" onchange="this.form.submit()" aria-label="{l}"><option value="">{l}: all</option>{options}</select>"#,
                c = esc(&f.column),
                l = esc(&f.label)
            )
        })
        .collect();
    let filter_query: String = chosen.iter().map(|(c, v)| format!("&filter_{c}={}", url_part(v))).collect();
    let actions: String = r
        .actions
        .iter()
        .enumerate()
        .map(|(i, (name, _))| format!(r#"<option value="action:{i}">{}</option>"#, esc(name)))
        .collect();
    let search_box = format!(
        r#"<form method="get" class="filters">{}{filters}</form>"#,
        if searchable.is_empty() {
            String::new()
        } else {
            format!(r#"<input name="search" value="{}" placeholder="Search…">"#, esc(&search))
        }
    );
    let pages = format!(
        r#"<div class="pages"><span class="muted">{total} rows · page {page} of {last}</span>{prev}{next}</div>"#,
        prev = if page > 1 {
            format!(
                r#"<a href="?page={}&sort={sort}&direction={direction}&search={}{filter_query}">← Previous</a>"#,
                page - 1,
                url_part(&search)
            )
        } else {
            String::new()
        },
        next = if page < last {
            format!(
                r#"<a href="?page={}&sort={sort}&direction={direction}&search={}{filter_query}">Next →</a>"#,
                page + 1,
                url_part(&search)
            )
        } else {
            String::new()
        },
    );
    layout(
        &r.label,
        &format!(
            r#"<div class="top"><h1>{label}</h1>{search_box}<span><a href="/admin/{t}/export?search={s}{filter_query}">Export CSV</a> <a class="button" href="/admin/{t}/create">New</a></span></div>
            <form id="bulk" method="post" action="/admin/{t}/bulk" class="bulk" onsubmit="return confirm('Apply to the selected rows?')">
              <input type="hidden" name="_token" value="{token}">
              <select name="do" aria-label="With the selected rows"><option value="delete">Delete selected</option>{actions}</select><button>Apply</button>
            </form>
            <table><tr><th></th>{head}<th></th></tr>{body}</table>{pages}"#,
            label = esc(&r.label),
            t = esc(&r.table),
            s = url_part(&search),
        ),
    )
}

/// Delete or run an action on the ticked rows.
async fn bulk(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let ids: Vec<i64> = match req.all().get("ids") {
        Some(Value::Array(items)) => items.iter().filter_map(|i| text_of(i).parse().ok()).collect(),
        Some(one) => text_of(one).parse().ok().into_iter().collect(),
        None => Vec::new(),
    };
    let back = format!("/admin/{}", r.table);
    if ids.is_empty() {
        return response::redirect(back).with("status", "Nothing was selected.");
    }
    let what = req.input("do").unwrap_or_default();
    let message = match what.strip_prefix("action:").and_then(|i| i.parse::<usize>().ok()) {
        Some(i) => {
            let (_, run) = r.actions.get(i).ok_or_else(|| Error::status(404))?;
            run(ids).await?
        }
        None => {
            let gone = table(&r.table).where_in("id", ids).delete().await?;
            format!("{gone} deleted.")
        }
    };
    response::redirect(back).with("status", message)
}

/// The list, as it's filtered and searched, as CSV.
async fn export(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let search = req.query("search").unwrap_or_default();
    let mut q = table(&r.table);
    for f in &r.filters {
        if let Some(value) = req.query(&format!("filter_{}", f.column)).filter(|v| !v.is_empty()) {
            q = q.where_(&f.column, value);
        }
    }
    let searchable: Vec<&Field> = r.fields.iter().filter(|f| f.searchable).collect();
    if !search.is_empty() && !searchable.is_empty() {
        let pattern = format!("%{}%", search.replace(['%', '_'], ""));
        q = q.where_group(|mut g| {
            for (i, f) in searchable.iter().enumerate() {
                g = if i == 0 {
                    g.where_op(&f.column, "like", &pattern)
                } else {
                    g.or_where_op(&f.column, "like", &pattern)
                };
            }
            g
        });
    }
    let rows = q.order_by("id", "asc").limit(50_000).get().await?;
    let columns: Vec<&Field> = r.fields.iter().filter(|f| f.kind != Kind::Password).collect();
    let cell = |text: String| {
        // A leading = + - @ would run as a formula in a spreadsheet.
        let text = if text.starts_with(['=', '+', '-', '@']) { format!("'{text}") } else { text };
        if text.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text
        }
    };
    let header: Vec<String> =
        std::iter::once("id".to_string()).chain(columns.iter().map(|f| cell(f.label.clone()))).collect();
    let mut csv = header.join(",") + "\r\n";
    for row in &rows {
        let line: Vec<String> = std::iter::once(text_of(&row["id"]))
            .chain(columns.iter().map(|f| cell(text_of(&row[&f.column]))))
            .collect();
        csv.push_str(&line.join(","));
        csv.push_str("\r\n");
    }
    let mut res = response::text(csv)?;
    res.headers_mut().insert("content-type", "text/csv; charset=utf-8".parse().unwrap());
    let disposition = format!("attachment; filename=\"{}.csv\"", r.table);
    res.headers_mut().insert("content-disposition", disposition.parse().unwrap());
    Ok(res)
}

async fn input(field: &Field, value: &Value) -> String {
    let name = esc(&field.column);
    let old = session::old(&field.column);
    let current = old.clone().unwrap_or_else(|| text_of(value));
    let required =
        if field.rules.split('|').any(|r| r == "required") && field.kind != Kind::Password { " required" } else { "" };
    match field.kind {
        Kind::Textarea => format!(r#"<textarea name="{name}" id="{name}"{required}>{}</textarea>"#, esc(&current)),
        Kind::Image => {
            let path = text_of(value);
            let preview = rustvel_storage::disk(&field.disk)
                .url(&path)
                .filter(|_| !path.is_empty())
                .map(|url| format!(r#"<img class="thumb" src="{}" alt=""> "#, esc(&url)))
                .unwrap_or_default();
            format!(r#"{preview}<input type="file" name="{name}" id="{name}" accept="image/*">"#)
        }
        Kind::Boolean => {
            let on = old
                .map(|o| o == "1" || o == "on")
                .unwrap_or(matches!(value, Value::Bool(true)) || value.as_i64() == Some(1));
            format!(
                r#"<input type="hidden" name="{name}" value="0"><input type="checkbox" name="{name}" id="{name}" value="1"{}>"#,
                if on { " checked" } else { "" }
            )
        }
        Kind::Select | Kind::BelongsTo => {
            let options: Vec<(String, String)> = match &field.related {
                Some((related, display)) => table(related)
                    .select(&["id", display])
                    .order_by(display, "asc")
                    .limit(500)
                    .get()
                    .await
                    .unwrap_or_default()
                    .iter()
                    .map(|row| (text_of(&row["id"]), text_of(&row[display.as_str()])))
                    .collect(),
                None => field.options.clone(),
            };
            let items: String = options
                .iter()
                .map(|(v, l)| {
                    format!(
                        r#"<option value="{}"{}>{}</option>"#,
                        esc(v),
                        if *v == current { " selected" } else { "" },
                        esc(l)
                    )
                })
                .collect();
            format!(r#"<select name="{name}" id="{name}"{required}><option value=""></option>{items}</select>"#)
        }
        _ => {
            let kind = match field.kind {
                Kind::Email => "email",
                Kind::Number => "number\" step=\"any",
                Kind::Password => "password",
                Kind::Date => "date",
                Kind::DateTime => "datetime-local",
                _ => "text",
            };
            let shown = if field.kind == Kind::Password {
                String::new()
            } else {
                current.replace(' ', if field.kind == Kind::DateTime { "T" } else { " " })
            };
            format!(r#"<input type="{kind}" name="{name}" id="{name}" value="{}"{required}>"#, esc(&shown))
        }
    }
}

async fn form(r: &Resource, row: Option<&Map<String, Value>>) -> rustvel_http::Result {
    let errors = session::errors();
    let mut fields = String::new();
    for f in &r.fields {
        let value = row.and_then(|row| row.get(&f.column)).cloned().unwrap_or(Value::Null);
        let error = errors.first(&f.column).map(|e| format!(r#"<p class="error">{}</p>"#, esc(e))).unwrap_or_default();
        fields.push_str(&format!(
            r#"<label for="{c}">{l}</label>{i}{error}"#,
            c = esc(&f.column),
            l = esc(&f.label),
            i = input(f, &value).await
        ));
    }
    let (title, action, method) = match row {
        Some(row) => (
            format!("Edit {} #{}", r.label, text_of(&row["id"])),
            format!("/admin/{}/{}", r.table, text_of(&row["id"])),
            r#"<input type="hidden" name="_method" value="PUT">"#,
        ),
        None => (format!("New · {}", r.label), format!("/admin/{}", r.table), ""),
    };
    layout(
        &title,
        &format!(
            r#"<h1>{t}</h1><form class="card" method="post" action="{a}" enctype="multipart/form-data"><input type="hidden" name="_token" value="{token}">{method}{fields}
            <p style="margin-top:18px"><button>Save</button> <a href="/admin/{table}" class="muted">Cancel</a></p></form>"#,
            t = esc(&title),
            a = esc(&action),
            token = session::csrf_token(),
            table = esc(&r.table),
        ),
    )
}

async fn create(req: Request) -> rustvel_http::Result {
    allowed().await?;
    form(resource(&req)?, None).await
}

async fn edit(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let row = table(&r.table).where_("id", id(&req)?).first().await?.ok_or_else(|| Error::status(404))?;
    form(r, Some(&row)).await
}

/// The validated values, ready for the table.
async fn values(req: &Request, r: &Resource, editing: bool) -> Result<Map<String, Value>, Error> {
    let rules: Vec<(String, String)> = r
        .fields
        .iter()
        .map(|f| {
            let mut rules = if matches!(f.kind, Kind::Password | Kind::Image) && editing {
                f.rules.replace("required", "nullable")
            } else {
                f.rules.clone()
            };
            if f.kind == Kind::Image {
                rules.push_str("|image");
            }
            (f.column.clone(), rules)
        })
        .collect();
    let rules: Vec<(&str, &str)> = rules.iter().map(|(c, r)| (c.as_str(), r.as_str())).collect();
    req.validate_with(&rules).await?;
    let mut out = Map::new();
    for f in &r.fields {
        if f.kind == Kind::Image {
            if let Some(file) = req.file(&f.column) {
                let path = file.store(&f.disk, &r.table).await.map_err(|e| Error::Internal(e.into()))?;
                out.insert(f.column.clone(), Value::String(path));
            }
            continue;
        }
        // A checkbox comes after its hidden "0" twin, so the last value sent is the one that counts.
        let raw = if f.kind == Kind::Boolean {
            req.all().get(&f.column).map(text_of).unwrap_or_default()
        } else {
            req.input(&f.column).unwrap_or_default()
        };
        let value = match f.kind {
            Kind::Boolean => Value::from(i64::from(raw == "1" || raw == "on")),
            Kind::Password if raw.is_empty() => continue,
            Kind::Password => Value::String(rustvel_crypto::hash::make(&raw).map_err(|e| Error::Internal(e.into()))?),
            Kind::Number | Kind::BelongsTo if raw.is_empty() => Value::Null,
            Kind::Number | Kind::BelongsTo => raw
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| raw.parse::<f64>().map(Value::from))
                .unwrap_or(Value::Null),
            Kind::DateTime => Value::String(raw.replace('T', " ")),
            _ if raw.is_empty() => Value::Null,
            _ => Value::String(raw),
        };
        out.insert(f.column.clone(), value);
    }
    if r.timestamps {
        out.insert("updated_at".into(), rustvel_core::time::now().into());
        if !editing {
            out.insert("created_at".into(), rustvel_core::time::now().into());
        }
    }
    Ok(out)
}

async fn store(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let data = values(&req, r, false).await?;
    table(&r.table).insert(Value::Object(data)).await?;
    response::redirect(format!("/admin/{}", r.table)).with("status", format!("{} saved.", r.label))
}

async fn update(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let id = id(&req)?;
    let data = values(&req, r, true).await?;
    if table(&r.table).where_("id", id).update(Value::Object(data)).await? == 0 {
        return Err(Error::status(404));
    }
    response::redirect(format!("/admin/{}", r.table)).with("status", format!("#{id} updated."))
}

async fn destroy(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let r = resource(&req)?;
    let id = id(&req)?;
    table(&r.table).where_("id", id).delete().await?;
    response::redirect(format!("/admin/{}", r.table)).with("status", format!("#{id} deleted."))
}
