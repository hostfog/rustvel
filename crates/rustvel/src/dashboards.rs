//! Built-in pages for running an app: the queue dashboard (`/rustvel/queues`), the request inspector
//! (`/rustvel/inspector`) and Metrics, live performance numbers (`/rustvel/metrics`).
//!
//! ```ignore
//! App::new().web(routes::web).queue_dashboard().inspector().metrics()
//! ```
//!
//! Both open only in the `local` environment, unless a gate named `view-dashboards` says who may see them:
//!
//! ```ignore
//! gate::define("view-dashboards", |user, _| async move { user == Some(1) });
//! ```

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

use axum::extract::Request as AxumRequest;
use axum::middleware::Next;
use axum::response::Response;
use rustvel_http::{response, Error, Request};
use rustvel_routing::route;
use serde_json::{json, Value};

async fn allowed() -> Result<(), Error> {
    let ok = if crate::gate::has("view-dashboards") {
        crate::gate::allows("view-dashboards", ()).await
    } else {
        rustvel_core::config::get_or("app.env", "local".to_string()) == "local"
    };
    crate::gate::ensure(ok)
}

fn page(title: &str, script: &str) -> rustvel_http::Result {
    let token = rustvel_http::session::csrf_token();
    response::html(format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="csrf-token" content="{token}">
<title>{title} · Rustvel</title>
<style>
:root {{ --bg:#f6f6f7; --card:#fff; --text:#18181b; --muted:#71717a; --line:#e4e4e7; --accent:#e8590c; --bad:#dc2626; --good:#16a34a; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg:#111113; --card:#1b1b1f; --text:#ececef; --muted:#9b9ba4; --line:#2c2c31; }} }}
* {{ box-sizing:border-box }}
body {{ margin:0; background:var(--bg); color:var(--text); font:14px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif }}
header {{ display:flex; gap:16px; align-items:center; padding:14px 20px; border-bottom:1px solid var(--line); background:var(--card) }}
header b {{ color:var(--accent) }} header a {{ color:var(--muted); text-decoration:none }} header a.on {{ color:var(--text); font-weight:600 }}
main {{ max-width:1100px; margin:0 auto; padding:20px 16px }}
.grid {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(160px,1fr)); gap:12px; margin-bottom:20px }}
.card {{ background:var(--card); border:1px solid var(--line); border-radius:8px; padding:14px 16px }}
.card small {{ color:var(--muted); display:block }} .card strong {{ font-size:22px }}
h2 {{ font-size:15px; margin:24px 0 8px }}
table {{ width:100%; border-collapse:collapse; background:var(--card); border:1px solid var(--line); border-radius:8px; overflow:hidden }}
th,td {{ text-align:left; padding:8px 10px; border-bottom:1px solid var(--line); vertical-align:top }}
th {{ color:var(--muted); font-weight:500; font-size:12px }}
td code {{ font-size:12px; word-break:break-all }}
.muted {{ color:var(--muted) }} .bad {{ color:var(--bad) }} .good {{ color:var(--good) }}
button {{ border:1px solid var(--line); background:var(--card); color:var(--text); border-radius:6px; padding:3px 10px; cursor:pointer }}
.bar {{ height:6px; background:var(--line); border-radius:3px; overflow:hidden }} .bar i {{ display:block; height:100%; background:var(--accent) }}
.spark {{ display:flex; gap:2px; align-items:flex-end; height:40px }} .spark i {{ flex:1; background:var(--accent); opacity:.7; min-height:1px }}
tr.open td {{ background:color-mix(in srgb, var(--accent) 6%, transparent) }} tr.detail td {{ padding:0 10px 12px }}
</style>
</head>
<body>
<header><b>Rustvel</b><a href="/rustvel/metrics" class="{p}">Metrics</a><a href="/rustvel/queues" class="{q}">Queues</a><a href="/rustvel/inspector" class="{i}">Inspector</a></header>
<main id="app"><p class="muted">Loading…</p></main>
<script>
const csrf = document.querySelector('meta[name=csrf-token]').content;
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({{"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;"}})[c]);
const post = (url) => fetch(url, {{ method: "POST", headers: {{ "x-csrf-token": csrf, accept: "application/json" }} }}).then(load);
{script}
load(); setInterval(load, 3000);
</script>
</body>
</html>"#,
        p = if title == "Metrics" { "on" } else { "" },
        q = if title == "Queues" { "on" } else { "" },
        i = if title == "Inspector" { "on" } else { "" },
    ))
}

// ---------------------------------------------------------------- queues

pub(crate) fn queue_routes() {
    route::get("/rustvel/queues", queue_page);
    route::get("/rustvel/queues/stats", queue_stats);
    route::post("/rustvel/queues/failed/{id}/retry", retry_failed);
    route::post("/rustvel/queues/failed/{id}/forget", forget_failed);
    route::post("/rustvel/queues/failed/retry-all", |_req: Request| async {
        allowed().await?;
        rustvel_queue::retry(None).await?;
        response::json(json!({ "ok": true }))
    });
    route::post("/rustvel/queues/failed/forget-all", |_req: Request| async {
        allowed().await?;
        rustvel_db::table("failed_jobs").delete().await?;
        response::json(json!({ "ok": true }))
    });
}

/// Runs and failures per job name over the last hour, counted in this process.
static JOB_COUNTS: Mutex<Vec<(i64, String, &'static str)>> = Mutex::new(Vec::new());

fn count_job(name: &str, status: &'static str) {
    let now = rustvel_core::time::unix();
    let mut all = JOB_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(at, _, _)| now - at < 3600);
    all.push((now, name.to_string(), status));
}

fn job_numbers() -> Vec<Value> {
    let all = JOB_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    let mut names: Vec<String> = all.iter().map(|(_, n, _)| n.clone()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .map(|name| {
            let count = |s: &str| all.iter().filter(|(_, n, st)| *n == name && *st == s).count();
            json!({ "job": name, "done": count("done"), "errors": count("error"), "queued": count("queued") })
        })
        .collect()
}

async fn queue_page() -> rustvel_http::Result {
    allowed().await?;
    page(
        "Queues",
        r#"async function load() {
  const s = await fetch("/rustvel/queues/stats", { headers: { accept: "application/json" } }).then((r) => r.json());
  const max = Math.max(1, ...s.throughput);
  document.getElementById("app").innerHTML = `
    <div class="grid">
      <div class="card"><small>Jobs per minute (last hour)</small><strong>${(s.throughput.reduce((a, b) => a + b, 0) / 60).toFixed(1)}</strong></div>
      <div class="card"><small>Waiting</small><strong>${s.queues.reduce((a, q) => a + q.size, 0)}</strong></div>
      <div class="card"><small>Failed</small><strong class="${s.failed_total ? "bad" : ""}">${s.failed_total}</strong></div>
      <div class="card"><small>Driver</small><strong>${esc(s.driver)}</strong></div>
    </div>
    <div class="card"><small>Finished jobs, each minute of the last hour</small>
      <div class="spark">${s.throughput.map((n) => `<i style="height:${(n / max) * 100}%" title="${n}"></i>`).join("")}</div></div>
    <h2>Queues</h2>
    <table><tr><th>Queue</th><th>Waiting</th></tr>
      ${s.queues.map((q) => `<tr><td>${esc(q.name)}</td><td>${q.size}</td></tr>`).join("")}</table>
    <h2>Jobs in the last hour</h2>
    <table><tr><th>Job</th><th>Queued</th><th>Done</th><th>Errors</th></tr>
      ${s.jobs.map((j) => `<tr><td>${esc(j.job)}</td><td>${j.queued}</td><td class="good">${j.done}</td><td class="${j.errors ? "bad" : ""}">${j.errors}</td></tr>`).join("")
        || '<tr><td colspan="4" class="muted">No jobs ran in this process yet.</td></tr>'}</table>
    ${s.waiting.length ? `<h2>Waiting</h2><table><tr><th>#</th><th>Job</th><th>Queue</th><th>Tries</th></tr>
      ${s.waiting.map((w) => `<tr><td>${w.id}</td><td>${esc(w.job)}</td><td>${esc(w.queue)}</td><td>${w.attempts}</td></tr>`).join("")}</table>` : ""}
    <h2>Batches</h2>
    <table><tr><th>#</th><th>Name</th><th style="width:40%">Progress</th><th>Failed</th><th></th></tr>
      ${s.batches.map((b) => `<tr><td>${b.id}</td><td>${esc(b.name)}</td>
        <td><div class="bar"><i style="width:${b.progress}%"></i></div><small class="muted">${b.total - b.pending} of ${b.total}</small></td>
        <td class="${b.failed ? "bad" : ""}">${b.failed}</td><td>${b.finished ? '<span class="good">finished</span>' : "running"}</td></tr>`).join("")
        || '<tr><td colspan="5" class="muted">No batches yet.</td></tr>'}</table>
    <h2>Failed jobs ${s.failed_total ? `<button onclick="post('/rustvel/queues/failed/retry-all')">Retry all</button>
      <button onclick="confirm('Delete every failed job?') && post('/rustvel/queues/failed/forget-all')">Delete all</button>` : ""}</h2>
    <table><tr><th>#</th><th>Job</th><th>Queue</th><th>Error</th><th>Failed at</th><th></th></tr>
      ${s.failed.map((f) => `<tr><td>${f.id}</td><td>${esc(f.job)}</td><td>${esc(f.queue)}</td><td><code>${esc(f.exception)}</code></td>
        <td class="muted">${esc(f.failed_at)}</td>
        <td><button onclick="post('/rustvel/queues/failed/${f.id}/retry')">Retry</button>
            <button onclick="post('/rustvel/queues/failed/${f.id}/forget')">Delete</button></td></tr>`).join("")
        || '<tr><td colspan="6" class="muted">No failed jobs.</td></tr>'}</table>`;
}"#,
    )
}

async fn queue_stats() -> rustvel_http::Result {
    allowed().await?;
    let names: Vec<String> = rustvel_core::config::get_or("queue.dashboard_queues", vec!["default".to_string()]);
    let mut queues = Vec::new();
    for name in &names {
        queues.push(json!({ "name": name, "size": rustvel_queue::size(name).await.unwrap_or(0) }));
    }
    let failed_rows = rustvel_db::table("failed_jobs").latest("id").limit(50).get().await.unwrap_or_default();
    let failed: Vec<Value> = failed_rows
        .iter()
        .map(|row| {
            let payload: Value = serde_json::from_str(row["payload"].as_str().unwrap_or("{}")).unwrap_or_default();
            json!({ "id": row["id"], "queue": row["queue"], "job": payload["job"], "exception": row["exception"], "failed_at": row["failed_at"] })
        })
        .collect();
    let mut batches = Vec::new();
    for row in rustvel_db::table("job_batches").latest("id").limit(20).get().await.unwrap_or_default() {
        if let Ok(Some(b)) = rustvel_queue::batch(row["id"].as_i64().unwrap_or(0)).await {
            let progress = b.progress();
            let mut value = serde_json::to_value(&b).unwrap_or_default();
            value["progress"] = progress.into();
            batches.push(value);
        }
    }
    let waiting: Vec<Value> = if rustvel_core::config::get_or("queue.driver", "sync".to_string()) == "database" {
        rustvel_db::table("jobs")
            .oldest("id")
            .limit(25)
            .get()
            .await
            .unwrap_or_default()
            .iter()
            .map(|row| {
                let payload: Value = serde_json::from_str(row["payload"].as_str().unwrap_or("{}")).unwrap_or_default();
                json!({ "id": row["id"], "queue": row["queue"], "job": payload["job"], "attempts": row["attempts"],
                        "available_at": row["available_at"] })
            })
            .collect()
    } else {
        Vec::new()
    };
    response::json(json!({
        "jobs": job_numbers(),
        "waiting": waiting,
        "driver": rustvel_core::config::get_or("queue.driver", "sync".to_string()),
        "queues": queues,
        "failed": failed,
        "failed_total": rustvel_db::table("failed_jobs").count().await.unwrap_or(0),
        "batches": batches,
        "throughput": rustvel_queue::throughput(60).await,
    }))
}

async fn retry_failed(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let id = req.param("id").and_then(|id| id.parse().ok()).ok_or_else(|| Error::status(404))?;
    rustvel_queue::retry(Some(id)).await?;
    response::json(json!({ "ok": true }))
}

async fn forget_failed(req: Request) -> rustvel_http::Result {
    allowed().await?;
    let id: i64 = req.param("id").and_then(|id| id.parse().ok()).ok_or_else(|| Error::status(404))?;
    rustvel_db::table("failed_jobs").where_("id", id).delete().await?;
    response::json(json!({ "ok": true }))
}

// ---------------------------------------------------------------- inspector

const KEEP: usize = 500;

static ENTRIES: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

tokio::task_local! {
    static CURRENT: u64;
    /// The user a request turned out to be, seen from inside it: the session is gone by the time the response
    /// comes back out.
    static SEEN_USER: std::cell::Cell<Option<i64>>;
}

pub(crate) fn note_user(id: i64) {
    let _ = SEEN_USER.try_with(|seen| seen.set(Some(id)));
}

/// Inside the session: notes who the request is for, for the pages above.
pub(crate) async fn note_session_user(req: AxumRequest, next: Next) -> Response {
    let res = next.run(req).await;
    crate::auth::id();
    res
}

/// Runs a request, returning its response and the user it was for.
async fn run_seeing_user(req: AxumRequest, next: Next) -> (Response, Option<i64>) {
    // Metrics and the inspector both wrap the request: the outer one's cell serves both.
    if SEEN_USER.try_with(|_| ()).is_ok() {
        let res = next.run(req).await;
        return (res, SEEN_USER.with(|s| s.get()));
    }
    SEEN_USER
        .scope(std::cell::Cell::new(None), async move {
            let res = next.run(req).await;
            (res, SEEN_USER.with(|s| s.get()))
        })
        .await
}

fn record(kind: &str, mut entry: Value) {
    // The dashboards' own requests run as request 0 and aren't recorded.
    if CURRENT.try_with(|id| *id) == Ok(0) {
        return;
    }
    entry["kind"] = kind.into();
    entry["at"] = rustvel_core::time::now().into();
    if entry.get("request").is_none() {
        entry["request"] = CURRENT.try_with(|id| *id).ok().into();
    }
    let mut all = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
    all.push_front(entry);
    all.truncate(KEEP);
}

/// The inspector's entries, newest first. For tests and tools.
pub fn entries() -> Vec<Value> {
    ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
}

pub(crate) fn start_inspector() {
    rustvel_db::listen(|sql, binds, ms| {
        record("query", json!({ "sql": sql, "bindings": binds, "ms": (ms * 100.0).round() / 100.0 }));
    });
    rustvel_mail::listen(|m| {
        record("mail", json!({ "to": m.to, "subject": m.subject, "attachments": m.attachments.len() }));
    });
    rustvel_queue::listen(|queue, payload, what| {
        record("job", json!({ "queue": queue, "job": payload["job"], "status": what }));
    });
}

/// Starts counting jobs for the queue dashboard.
pub(crate) fn start_job_counts() {
    rustvel_queue::listen(|_queue, payload, what| {
        count_job(
            payload["job"].as_str().unwrap_or("?"),
            if what == "queued" {
                "queued"
            } else if what == "done" {
                "done"
            } else {
                "error"
            },
        )
    });
}

/// Records every request (outside `/rustvel`) with what it did.
pub(crate) async fn inspect(req: AxumRequest, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/rustvel/") {
        return CURRENT.scope(0, next.run(req)).await;
    }
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let method = req.method().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    let agent = req.headers().get("user-agent").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let started = Instant::now();
    let (res, user) = CURRENT.scope(id, run_seeing_user(req, next)).await;
    let status = res.status().as_u16();
    record(
        "request",
        json!({
            "id": id,
            "request": id,
            "method": method,
            "path": path,
            "query": query,
            "agent": agent,
            "status": status,
            "ms": (started.elapsed().as_secs_f64() * 100_000.0).round() / 100.0,
            "user": user,
        }),
    );
    if status >= 500 {
        record("error", json!({ "request": id, "method": method, "path": path, "status": status }));
    }
    res
}

pub(crate) fn inspector_routes() {
    route::get("/rustvel/inspector", inspector_page);
    route::get("/rustvel/inspector/entries", inspector_entries);
    route::post("/rustvel/inspector/clear", |_req: Request| async {
        allowed().await?;
        ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clear();
        response::json(json!({ "ok": true }))
    });
}

async fn inspector_entries() -> rustvel_http::Result {
    allowed().await?;
    response::json(entries())
}

async fn inspector_page() -> rustvel_http::Result {
    allowed().await?;
    page(
        "Inspector",
        r#"let open = null, tab = "request", filter = "";
async function load() {
  const all = await fetch("/rustvel/inspector/entries", { headers: { accept: "application/json" } }).then((r) => r.json());
  const of = (kind) => all.filter((e) => e.kind === kind && (!filter || JSON.stringify(e).toLowerCase().includes(filter.toLowerCase())));
  const related = (id) => all.filter((e) => e.request === id && e.kind !== "request");
  const tabs = ["request", "query", "mail", "job", "error"].map((k) =>
    `<button onclick="tab='${k}';load()" style="${tab === k ? "border-color:var(--accent)" : ""}">${k === "query" ? "queries" : k + "s"} (${of(k).length})</button>`).join(" ");
  const rows = {
    request: (e) => `<tr class="${open === e.id ? "open" : ""}" onclick="open=${open === e.id ? "null" : e.id};load()" style="cursor:pointer">
        <td>${esc(e.method)}</td><td>${esc(e.path)}</td><td class="${e.status >= 500 ? "bad" : e.status >= 400 ? "" : "good"}">${e.status}</td>
        <td>${e.ms} ms</td><td>${related(e.id).filter((x) => x.kind === "query").length}</td><td class="muted">${esc(e.at)}</td></tr>` +
      (open === e.id ? `<tr class="detail"><td colspan="6"><small class="muted">query</small> <code>${esc(e.query || "–")}</code>
        · <small class="muted">user</small> ${esc(e.user ?? "guest")} · <small class="muted">agent</small> ${esc(e.agent)}</td></tr>` : "") +
      (open === e.id ? `<tr class="detail"><td colspan="6">${related(e.id).map(detail).join("") || '<span class="muted">Nothing else happened.</span>'}</td></tr>` : ""),
    query: (e) => `<tr><td><code>${esc(e.sql)}</code><br><small class="muted">${esc(JSON.stringify(e.bindings))}</small></td><td class="${e.ms > 100 ? "bad" : ""}">${e.ms} ms</td><td class="muted">${esc(e.at)}</td></tr>`,
    mail: (e) => `<tr><td>${esc(e.subject)}</td><td>${esc(e.to.join(", "))}</td><td class="muted">${esc(e.at)}</td></tr>`,
    job: (e) => `<tr><td>${esc(e.job)}</td><td>${esc(e.queue)}</td><td class="${e.status === "error" ? "bad" : ""}">${esc(e.status)}</td><td class="muted">${esc(e.at)}</td></tr>`,
    error: (e) => `<tr><td class="bad">${e.status}</td><td>${esc(e.method)} ${esc(e.path)}</td><td class="muted">${esc(e.at)}</td></tr>`,
  };
  const heads = { request: "<th>Method</th><th>Path</th><th>Status</th><th>Time</th><th>Queries</th><th>At</th>",
    query: "<th>SQL</th><th>Time</th><th>At</th>", mail: "<th>Subject</th><th>To</th><th>At</th>", job: "<th>Job</th><th>Queue</th><th>Status</th><th>At</th>",
    error: "<th>Status</th><th>Request</th><th>At</th>" };
  const focused = document.activeElement && document.activeElement.id === "filter";
  document.getElementById("app").innerHTML = `<p>${tabs} <input id="filter" placeholder="Filter…" value="${esc(filter)}"
      oninput="filter=this.value;load()" style="padding:3px 8px;border:1px solid var(--line);border-radius:6px;background:var(--card);color:var(--text)">
      <button onclick="post('/rustvel/inspector/clear')" style="float:right">Clear</button></p>
    <table><tr>${heads[tab]}</tr>${of(tab).map(rows[tab]).join("") || '<tr><td class="muted" colspan="6">Nothing recorded yet.</td></tr>'}</table>`;
  if (focused) { const f = document.getElementById("filter"); f.focus(); f.setSelectionRange(f.value.length, f.value.length); }
}
function detail(e) {
  if (e.kind === "query") return `<div><small class="muted">query · ${e.ms} ms</small><br><code>${esc(e.sql)}</code></div>`;
  if (e.kind === "mail") return `<div><small class="muted">mail</small> ${esc(e.subject)} → ${esc(e.to.join(", "))}</div>`;
  return `<div><small class="muted">job</small> ${esc(e.job)} ${esc(e.status)}</div>`;
}"#,
    )
}

// ---------------------------------------------------------------- metrics

/// One minute of numbers.
#[derive(Default, Clone)]
struct Minute {
    at: i64,
    requests: u64,
    errors: u64,
    total_ms: f64,
    queries: u64,
    jobs: u64,
    job_errors: u64,
}

#[derive(Default)]
struct Metrics {
    minutes: VecDeque<Minute>,
    slow_requests: Vec<Value>,
    slow_queries: Vec<Value>,
    users: std::collections::HashMap<i64, u64>,
}

static METRICS: Mutex<Option<Metrics>> = Mutex::new(None);

fn with_metrics(f: impl FnOnce(&mut Metrics, &mut Minute)) {
    let minute = rustvel_core::time::unix() / 60;
    let mut all = METRICS.lock().unwrap_or_else(|e| e.into_inner());
    let metrics = all.get_or_insert_with(Metrics::default);
    if metrics.minutes.back().is_none_or(|m| m.at != minute) {
        metrics.minutes.push_back(Minute { at: minute, ..Minute::default() });
        while metrics.minutes.len() > 60 {
            metrics.minutes.pop_front();
        }
    }
    let mut current = metrics.minutes.pop_back().unwrap_or_default();
    f(metrics, &mut current);
    metrics.minutes.push_back(current);
}

/// Keeps the slowest `keep` entries, slowest first.
fn keep_slowest(list: &mut Vec<Value>, entry: Value, keep: usize) {
    list.push(entry);
    list.sort_by(|a, b| b["ms"].as_f64().unwrap_or(0.0).total_cmp(&a["ms"].as_f64().unwrap_or(0.0)));
    list.truncate(keep);
}

pub(crate) fn start_metrics() {
    rustvel_db::listen(|sql, _binds, ms| {
        let slow = rustvel_core::config::get_or("metrics.slow_query_ms", 100.0);
        with_metrics(|metrics, minute| {
            minute.queries += 1;
            if ms >= slow {
                keep_slowest(
                    &mut metrics.slow_queries,
                    json!({ "sql": sql, "ms": (ms * 10.0).round() / 10.0, "at": rustvel_core::time::now() }),
                    10,
                );
            }
        });
    });
    rustvel_queue::listen(|_queue, _payload, what| {
        with_metrics(|_, minute| match what {
            "done" => minute.jobs += 1,
            "error" => minute.job_errors += 1,
            _ => {}
        });
    });
}

/// Counts requests for Metrics.
pub(crate) async fn metrics_middleware(req: AxumRequest, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/rustvel/") {
        return next.run(req).await;
    }
    let method = req.method().to_string();
    let started = Instant::now();
    let (res, user) = run_seeing_user(req, next).await;
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let status = res.status().as_u16();
    let slow = rustvel_core::config::get_or("metrics.slow_request_ms", 1000.0);
    with_metrics(|metrics, minute| {
        minute.requests += 1;
        minute.total_ms += ms;
        if status >= 500 {
            minute.errors += 1;
        }
        if ms >= slow {
            let entry = json!({ "method": method, "path": path, "status": status, "ms": ms.round(), "at": rustvel_core::time::now() });
            keep_slowest(&mut metrics.slow_requests, entry, 10);
        }
        if let Some(user) = user {
            *metrics.users.entry(user).or_default() += 1;
        }
    });
    res
}

/// What this machine is doing, from `/proc` on Linux.
fn server_numbers() -> Value {
    let load =
        std::fs::read_to_string("/proc/loadavg").ok().and_then(|l| l.split_whitespace().next().map(str::to_string));
    let memory = std::fs::read_to_string("/proc/meminfo").ok().map(|info| {
        let field = |name: &str| {
            info.lines()
                .find(|l| l.starts_with(name))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0)
        };
        (field("MemTotal:"), field("MemAvailable:"))
    });
    let own = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines().find(|l| l.starts_with("VmRSS:")).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
    });
    json!({
        "cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "load": load,
        "memory_total_mb": memory.map(|(t, _)| t / 1024),
        "memory_used_mb": memory.map(|(t, a)| (t - a) / 1024),
        "app_memory_mb": own.map(|kb| kb / 1024),
    })
}

pub(crate) fn metrics_routes() {
    route::get("/rustvel/metrics", metrics_page);
    route::get("/rustvel/metrics/stats", |_req: Request| async {
        allowed().await?;
        response::json(metrics_stats().await)
    });
}

/// Metrics's numbers, as the page shows them.
pub async fn metrics_stats() -> Value {
    let (minutes, slow_requests, slow_queries, mut users) = {
        let all = METRICS.lock().unwrap_or_else(|e| e.into_inner());
        match all.as_ref() {
            Some(p) => (
                p.minutes.iter().cloned().collect::<Vec<_>>(),
                p.slow_requests.clone(),
                p.slow_queries.clone(),
                p.users.clone().into_iter().collect::<Vec<_>>(),
            ),
            None => Default::default(),
        }
    };
    users.sort_by_key(|u| std::cmp::Reverse(u.1));
    users.truncate(10);
    let now = rustvel_core::time::unix() / 60;
    let series = |f: &dyn Fn(&Minute) -> f64| -> Vec<f64> {
        ((now - 59)..=now).map(|at| minutes.iter().find(|m| m.at == at).map_or(0.0, f)).collect()
    };
    let requests: u64 = minutes.iter().map(|m| m.requests).sum();
    let total_ms: f64 = minutes.iter().map(|m| m.total_ms).sum();
    json!({
        "server": server_numbers(),
        "requests": requests,
        "errors": minutes.iter().map(|m| m.errors).sum::<u64>(),
        "average_ms": if requests == 0 { 0.0 } else { (total_ms / requests as f64 * 10.0).round() / 10.0 },
        "queries": minutes.iter().map(|m| m.queries).sum::<u64>(),
        "jobs": minutes.iter().map(|m| m.jobs).sum::<u64>(),
        "job_errors": minutes.iter().map(|m| m.job_errors).sum::<u64>(),
        "per_minute": series(&|m| m.requests as f64),
        "errors_per_minute": series(&|m| m.errors as f64),
        "slow_requests": slow_requests,
        "slow_queries": slow_queries,
        "users": users.iter().map(|(id, n)| json!({ "user": id, "requests": n })).collect::<Vec<_>>(),
    })
}

async fn metrics_page() -> rustvel_http::Result {
    allowed().await?;
    page(
        "Metrics",
        r#"async function load() {
  const s = await fetch("/rustvel/metrics/stats", { headers: { accept: "application/json" } }).then((r) => r.json());
  const max = Math.max(1, ...s.per_minute);
  const mem = s.server.memory_total_mb ? `${s.server.memory_used_mb} / ${s.server.memory_total_mb} MB` : "–";
  document.getElementById("app").innerHTML = `
    <div class="grid">
      <div class="card"><small>Requests (last hour)</small><strong>${s.requests}</strong></div>
      <div class="card"><small>Average response</small><strong>${s.average_ms} ms</strong></div>
      <div class="card"><small>Server errors</small><strong class="${s.errors ? "bad" : ""}">${s.errors}</strong></div>
      <div class="card"><small>Queries</small><strong>${s.queries}</strong></div>
      <div class="card"><small>Jobs (errors)</small><strong>${s.jobs} <span class="${s.job_errors ? "bad" : "muted"}">(${s.job_errors})</span></strong></div>
    </div>
    <div class="grid">
      <div class="card"><small>CPU load (${s.server.cpus} cores)</small><strong>${esc(s.server.load ?? "–")}</strong></div>
      <div class="card"><small>Memory used</small><strong>${mem}</strong></div>
      <div class="card"><small>This app</small><strong>${s.server.app_memory_mb ?? "–"} MB</strong></div>
    </div>
    <div class="card"><small>Requests each minute, last hour</small>
      <div class="spark">${s.per_minute.map((n, i) => `<i style="height:${(n / max) * 100}%;${s.errors_per_minute[i] ? "background:var(--bad)" : ""}" title="${n}"></i>`).join("")}</div></div>
    <h2>Slow requests</h2>
    <table><tr><th>Request</th><th>Status</th><th>Time</th><th>At</th></tr>
      ${s.slow_requests.map((r) => `<tr><td>${esc(r.method)} ${esc(r.path)}</td><td>${r.status}</td><td class="bad">${r.ms} ms</td><td class="muted">${esc(r.at)}</td></tr>`).join("")
        || '<tr><td colspan="4" class="muted">None. Requests over metrics.slow_request_ms (1000) show here.</td></tr>'}</table>
    <h2>Slow queries</h2>
    <table><tr><th>SQL</th><th>Time</th><th>At</th></tr>
      ${s.slow_queries.map((q) => `<tr><td><code>${esc(q.sql)}</code></td><td class="bad">${q.ms} ms</td><td class="muted">${esc(q.at)}</td></tr>`).join("")
        || '<tr><td colspan="3" class="muted">None. Queries over metrics.slow_query_ms (100) show here.</td></tr>'}</table>
    <h2>Busiest users</h2>
    <table><tr><th>User</th><th>Requests</th></tr>
      ${s.users.map((u) => `<tr><td>#${u.user}</td><td>${u.requests}</td></tr>`).join("") || '<tr><td colspan="2" class="muted">No signed-in requests yet.</td></tr>'}</table>`;
}"#,
    )
}
