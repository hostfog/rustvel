use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;

use axum::handler::HandlerWithoutStateExt;
use axum::middleware::from_fn;
use axum::Router;
use rustvel_http::{context, csrf, session};
use rustvel_routing::{url, RouteInfo, RouteTable};
use tower_http::services::ServeDir;

use crate::{console, kernel};

type CommandFuture = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;
type SeedFuture = Pin<Box<dyn Future<Output = rustvel_db::Result<()>> + Send>>;
pub(crate) type MigrationList = fn() -> Vec<Box<dyn rustvel_db::Migration>>;
pub(crate) type Seeder = Box<dyn Fn() -> SeedFuture + Send + Sync>;

pub(crate) struct Command {
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) run: Box<dyn Fn(Vec<String>) -> CommandFuture + Send + Sync>,
}

/// A Rustvel application.
///
/// ```ignore
/// fn main() -> std::io::Result<()> {
///     App::new()
///         .web(routes::web)       // sessions, CSRF, flash
///         .api(routes::api)       // under /api, no session
///         .start()
/// }
/// ```
pub struct App {
    web: Vec<fn()>,
    api: Vec<fn()>,
    plain: Vec<fn()>,
    boot: Vec<fn()>,
    pub(crate) commands: Vec<Command>,
    pub(crate) migrations: Vec<MigrationList>,
    pub(crate) seeder: Option<Seeder>,
    broadcasting: bool,
    queue_dashboard: bool,
    inspector: bool,
    metrics: bool,
    inertia: bool,
    pub(crate) extra_web: Vec<Box<dyn Fn() + Send + Sync>>,
    pub(crate) extra_plain: Vec<Box<dyn Fn() + Send + Sync>>,
    key_error: Option<String>,
}

impl App {
    /// Reads `.env` and `config/*.toml`, loads the app key and starts logging.
    pub fn new() -> Self {
        if let Err(err) = rustvel_core::boot() {
            eprintln!("Couldn't read the config: {err}");
            std::process::exit(1);
        }
        rustvel_core::init_logging();
        let mut app = Self::bare();
        app.key_error = rustvel_crypto::load_key().err().map(|e| e.to_string());
        app
    }

    /// An app that reads no files and uses a random key. For tests.
    pub fn bare() -> Self {
        Self {
            web: Vec::new(),
            api: Vec::new(),
            plain: Vec::new(),
            boot: Vec::new(),
            commands: Vec::new(),
            migrations: Vec::new(),
            seeder: None,
            broadcasting: false,
            queue_dashboard: false,
            inspector: false,
            metrics: false,
            inertia: false,
            extra_web: Vec::new(),
            extra_plain: Vec::new(),
            key_error: None,
        }
    }

    /// Adds browser routes: they get a session, flash data, `old()` input and CSRF protection.
    pub fn web(mut self, define: fn()) -> Self {
        self.web.push(define);
        self
    }

    /// Adds API routes under `/api`. No session or CSRF: authenticate them with tokens.
    pub fn api(mut self, define: fn()) -> Self {
        self.api.push(define);
        self
    }

    /// Adds routes with no group middleware and no prefix.
    pub fn routes(mut self, define: fn()) -> Self {
        self.plain.push(define);
        self
    }

    /// Serves the broadcasting WebSocket at `/broadcasting`, where browsers subscribe to channels. It's a web route,
    /// so private channels know who's signed in.
    pub fn broadcasting(mut self) -> Self {
        self.broadcasting = true;
        self
    }

    /// Serves the queue dashboard at `/rustvel/queues`: waiting and failed jobs, batches and throughput.
    pub fn queue_dashboard(mut self) -> Self {
        self.queue_dashboard = true;
        self
    }

    /// Records requests, queries, mail and jobs, shown at `/rustvel/inspector`. Meant for development.
    pub fn inspector(mut self) -> Self {
        self.inspector = true;
        self
    }

    /// Live performance numbers at `/rustvel/metrics`: requests, slow requests and queries, jobs, the server.
    pub fn metrics(mut self) -> Self {
        self.metrics = true;
        self
    }

    /// Serves Inertia pages from web routes. See [`crate::inertia`].
    pub fn inertia(mut self) -> Self {
        self.inertia = true;
        self
    }

    /// Makes the app an OAuth 2 server. See [`crate::oauth`].
    pub fn oauth(mut self) -> Self {
        self.extra_web.push(Box::new(crate::oauth::web_routes));
        self.extra_plain.push(Box::new(crate::oauth::plain_routes));
        self
    }

    /// Serves the admin panel at `/admin`. See [`crate::admin`].
    pub fn admin(mut self, panel: crate::admin::Panel) -> Self {
        crate::admin::install(panel);
        self.extra_web.push(Box::new(crate::admin::routes));
        self
    }

    /// Runs `f` once at start, before any request or command: register event listeners, scheduled tasks and the like.
    pub fn boot(mut self, f: fn()) -> Self {
        self.boot.push(f);
        self
    }

    /// Registers the app's migrations, for `migrate` and friends: usually `database::migrations::all`.
    pub fn migrations(mut self, list: MigrationList) -> Self {
        self.migrations.push(list);
        self
    }

    /// The function `db:seed` runs: usually `database::seeders::run`.
    pub fn seeder<F, Fut>(mut self, seed: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = rustvel_db::Result<()>> + Send + 'static,
    {
        self.seeder = Some(Box::new(move || Box::pin(seed())));
        self
    }

    pub(crate) fn all_migrations(&self) -> Vec<Box<dyn rustvel_db::Migration>> {
        self.migrations.iter().flat_map(|list| list()).collect()
    }

    /// Adds a console command, run as `cargo run -- name args...`.
    pub fn command<F, Fut>(mut self, name: &str, about: &str, run: F) -> Self
    where
        F: Fn(Vec<String>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = io::Result<()>> + Send + 'static,
    {
        self.commands.push(Command {
            name: name.to_string(),
            about: about.to_string(),
            run: Box::new(move |args| Box::pin(run(args))),
        });
        self
    }

    fn tables(&self) -> [RouteTable; 3] {
        let run = |defs: &[fn()]| defs.iter().for_each(|define| define());
        let broadcasting = self.broadcasting;
        [
            rustvel_routing::collect(|| {
                run(&self.web);
                if broadcasting {
                    rustvel_routing::route::get("/broadcasting", broadcasting_endpoint).name("broadcasting");
                }
                rustvel_routing::route::post("/live", crate::live::update).name("live");
                if self.queue_dashboard {
                    crate::dashboards::queue_routes();
                }
                if self.inspector {
                    crate::dashboards::inspector_routes();
                }
                if self.metrics {
                    crate::dashboards::metrics_routes();
                }
                self.extra_web.iter().for_each(|define| define());
            }),
            rustvel_routing::collect(|| rustvel_routing::route::prefix("/api").group(|| run(&self.api))),
            rustvel_routing::collect(|| {
                run(&self.plain);
                self.extra_plain.iter().for_each(|define| define());
            }),
        ]
    }

    pub(crate) fn run_boot(&self) {
        static VIEW_HELPERS: std::sync::Once = std::sync::Once::new();
        VIEW_HELPERS.call_once(|| {
            rustvel_view::function("__", |args| {
                let key = args.first().map(|v| v.to_string()).unwrap_or_default();
                let pairs = view_pairs(args.get(1));
                let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                crate::__(&key, &pairs).into()
            });
            rustvel_view::function("trans_choice", |args| {
                let key = args.first().map(|v| v.to_string()).unwrap_or_default();
                let count = args.get(1).and_then(|v| i64::try_from(v.clone()).ok()).unwrap_or(0);
                let pairs = view_pairs(args.get(2));
                let pairs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                crate::trans_choice(&key, count, &pairs).into()
            });
            rustvel_view::function("live", |args| {
                let name = args.first().map(|v| v.to_string()).unwrap_or_default();
                let props = args.get(1).and_then(|v| serde_json::to_value(v).ok()).unwrap_or_default();
                rustvel_view::ViewValue::from_safe_string(crate::live::render_blocking(&name, props))
            });
            rustvel_view::function("feature", |args| {
                let name = args.first().map(|v| v.to_string()).unwrap_or_default();
                crate::feature::active_blocking(&name).into()
            });
            rustvel_view::function("can", |args| {
                let ability = args.first().map(|v| v.to_string()).unwrap_or_default();
                let target = args.get(1).and_then(|v| serde_json::to_value(v).ok()).unwrap_or_default();
                crate::gate::allows_blocking(&ability, target).into()
            });
            rustvel_view::function("auth_check", |_| crate::auth::check().into());
            rustvel_view::function("auth_id", |_| crate::auth::id().into());
        });
        self.boot.iter().for_each(|f| f());
    }

    /// The finished router, with route names published for `route()`.
    ///
    /// Panics when two routes share a name or a path and method: both are mistakes to fix before serving.
    pub fn into_router(self) -> Router {
        self.run_boot();
        if self.inspector {
            static STARTED: std::sync::Once = std::sync::Once::new();
            STARTED.call_once(crate::dashboards::start_inspector);
        }
        if self.metrics {
            static STARTED: std::sync::Once = std::sync::Once::new();
            STARTED.call_once(crate::dashboards::start_metrics);
        }
        if self.queue_dashboard {
            static STARTED: std::sync::Once = std::sync::Once::new();
            STARTED.call_once(crate::dashboards::start_job_counts);
        }
        let (inspector, metrics) = (self.inspector, self.metrics);
        let [web, api, plain] = self.tables();
        // `/up` answers health checks, unless the app has a route of its own there.
        let own_up = [&web, &api, &plain].iter().any(|t| t.list().iter().any(|r| r.path == "/up"));

        let mut names = web.names();
        for (name, path) in api.names().into_iter().chain(plain.names()) {
            if let Some(other) = names.insert(name.clone(), path.clone()) {
                panic!("route name `{name}` is used twice: {other} and {path}");
            }
        }
        url::publish(names);

        let web = web.into_router();
        let web = if self.inertia { web.layer(from_fn(crate::inertia::middleware)) } else { web };
        let web = web.layer(from_fn(csrf::middleware)).layer(from_fn(crate::auth::recall));
        let web = if inspector || metrics { web.layer(from_fn(crate::dashboards::note_session_user)) } else { web };
        let web = web.layer(from_fn(session::middleware));
        let routes = Router::new()
            .merge(web)
            .merge(api.into_router())
            .merge(plain.into_router())
            .nest_service(
                "/storage",
                Router::new()
                    .fallback_service(ServeDir::new(rustvel_core::base_path().join("storage/app/public")))
                    .layer(from_fn(kernel::cache_assets)),
            )
            .fallback_service(
                Router::new()
                    .fallback_service(
                        ServeDir::new(rustvel_core::base_path().join("public"))
                            .fallback(kernel::not_found.into_service()),
                    )
                    .layer(from_fn(kernel::cache_assets)),
            );
        let routes = if own_up { routes } else { routes.route("/up", axum::routing::get(kernel::health)) };
        let routes = if inspector { routes.layer(from_fn(crate::dashboards::inspect)) } else { routes };
        let routes = if metrics { routes.layer(from_fn(crate::dashboards::metrics_middleware)) } else { routes };
        Router::new()
            .fallback_service(routes)
            .layer(from_fn(context::middleware))
            .layer(from_fn(crate::cors::middleware))
            .layer(from_fn(crate::support::maintenance))
            .layer(from_fn(kernel::security_headers))
            .layer(from_fn(kernel::log_request))
            .layer(from_fn(kernel::spoof_method))
            // Text answers are compressed for browsers that ask (gzip or brotli): `app.compression = false` to
            // leave that to a proxy in front.
            .layer(compression())
            // A handler that panics answers 500 instead of dropping the connection; the panic is logged.
            .layer(tower_http::catch_panic::CatchPanicLayer::custom(kernel::panicked))
    }

    pub fn route_list(&self) -> Vec<RouteInfo> {
        let [web, api, plain] = self.tables();
        let mut rows = web.list();
        for row in &mut rows {
            row.middleware.splice(0..0, ["session".to_string(), "csrf".to_string()]);
        }
        rows.extend(api.list());
        rows.extend(plain.list());
        rows.sort_by(|a, b| a.path.cmp(&b.path).then(a.methods.cmp(&b.methods)));
        rows
    }

    /// Serves on `app.host`:`app.port` (127.0.0.1:8000 by default) until Ctrl+C.
    pub async fn serve(self) -> io::Result<()> {
        let host: String = rustvel_core::config::get_or("app.host", "127.0.0.1".to_string());
        let port: u16 = rustvel_core::config::get_or("app.port", 8000);
        self.serve_on(&format!("{host}:{port}")).await
    }

    pub async fn serve_on(self, addr: &str) -> io::Result<()> {
        if let Some(err) = &self.key_error {
            eprintln!("{err}");
            std::process::exit(1);
        }
        let router = self.into_router();
        let listener = tokio::net::TcpListener::bind(addr).await?;
        let addr = listener.local_addr()?;
        tracing::info!("Rustvel {} running on http://{addr}", crate::VERSION);
        axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>())
            .with_graceful_shutdown(async {
                rustvel_core::shutdown_signal().await;
                tracing::info!("Shutting down: finishing requests in flight");
            })
            .await
    }

    /// Starts the async runtime and runs [`App::run`]. Use this from a plain `fn main`.
    pub fn start(self) -> io::Result<()> {
        tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(self.run())
    }

    /// Runs the command named on the command line; with none, serves the app.
    pub async fn run(self) -> io::Result<()> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        console::run(self, args).await
    }
}

/// gzip or brotli for clients that accept it, on the types worth compressing (not images, not tiny answers).
fn compression() -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    use axum::http::{Extensions, HeaderMap, StatusCode, Version};
    use tower_http::compression::predicate::{DefaultPredicate, Predicate};
    let enabled: bool = rustvel_core::config::get_or("app.compression", true);
    tower_http::compression::CompressionLayer::new().compress_when(
        DefaultPredicate::new().and(move |_: StatusCode, _: Version, _: &HeaderMap, _: &Extensions| enabled),
    )
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// `{"name": "Param"}` from a template, as replacement pairs.
fn view_pairs(value: Option<&rustvel_view::ViewValue>) -> Vec<(String, String)> {
    let Some(map) = value.and_then(|v| serde_json::to_value(v).ok()).and_then(|v| v.as_object().cloned()) else {
        return Vec::new();
    };
    map.into_iter().map(|(k, v)| (k, v.as_str().map_or_else(|| v.to_string(), str::to_string))).collect()
}

async fn broadcasting_endpoint(ws: rustvel_broadcast::WebSocketUpgrade) -> axum::response::Response {
    let user = crate::auth::id();
    ws.on_upgrade(move |socket| rustvel_broadcast::serve(socket, user))
}
