use axum::body::Body;
use axum::http::{header, Request as HttpReq, StatusCode};
use rustvel::prelude::*;
use tower::ServiceExt;

async fn hello(req: Request) -> Result {
    text(format!("Hello, {}!", req.param("name").unwrap_or("world")))
}

async fn whoami() -> Result {
    json(json_value!({ "user": "demo" }))
}

async fn needs_token(req: HttpRequest, next: Next) -> Result {
    match req.headers().get("authorization") {
        Some(v) if v == "Bearer secret" => Ok(next.run(req).await),
        _ => Err(Error::new(401, "Sign in first")),
    }
}

async fn tag(req: HttpRequest, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().append("x-trail", "tag".parse().unwrap());
    res
}

struct PostController;

impl Controller for PostController {
    async fn index(&self, _req: Request) -> Result {
        json(["first", "second"])
    }

    async fn store(&self, req: Request) -> Result {
        let title = req.input("title").unwrap_or_default();
        abort_if!(title.is_empty(), 422, "The title is required");
        redirect(route("posts.show", 3))
    }

    async fn show(&self, req: Request) -> Result {
        let id: u32 = req.param("post").and_then(|p| p.parse().ok()).unwrap_or(0);
        if id > 10 {
            abort!(404);
        }
        text(format!("post {id}"))
    }

    async fn update(&self, req: Request) -> Result {
        text(format!("updated {} via {}", req.param("post").unwrap_or("?"), req.method()))
    }

    async fn destroy(&self, req: Request) -> Result {
        text(format!("deleted {}", req.param("post").unwrap_or("?")))
    }
}

fn web() {
    route::get("/", rustvel::welcome).name("home");
    route::get("/hello/{name}", hello).name("hello");
    route::redirect("/old", "/");
    route::resource("/posts", PostController);

    route::prefix("/api").name("api.").middleware(tag).group(|| {
        route::get("/ping", || async { "pong" }).name("ping");
        route::middleware(needs_token).group(|| {
            route::get("/me", whoami).name("me");
        });
    });
}

async fn call(
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut req = HttpReq::builder().method(method).uri(uri);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let res =
        App::bare().routes(web).into_router().oneshot(req.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

async fn get(uri: &str) -> (StatusCode, String) {
    let (status, _, body) = call("GET", uri, &[], "").await;
    (status, body)
}

#[tokio::test]
async fn plain_routes() {
    assert!(get("/").await.1.contains("Get started by editing"));
    assert_eq!(get("/hello/Param").await, (StatusCode::OK, "Hello, Param!".into()));
    let (status, headers, _) = call("GET", "/old", &[], "").await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(headers[header::LOCATION], "/");
}

#[tokio::test]
async fn unknown_paths_are_404() {
    let (status, body) = get("/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("404"));
}

#[tokio::test]
async fn resource_routes() {
    assert_eq!(get("/posts").await, (StatusCode::OK, r#"["first","second"]"#.into()));
    assert_eq!(get("/posts/7").await, (StatusCode::OK, "post 7".into()));
    assert_eq!(get("/posts/99").await.0, StatusCode::NOT_FOUND);
    // not written in the controller, so 404
    assert_eq!(get("/posts/create").await.0, StatusCode::NOT_FOUND);

    let form = [("content-type", "application/x-www-form-urlencoded")];
    let (status, headers, _) = call("POST", "/posts", &form, "title=Hi").await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(headers[header::LOCATION], "/posts/3");

    let (status, _, body) = call("POST", "/posts", &form, "title=").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("The title is required"));

    let (_, _, body) = call("PATCH", "/posts/5", &[], "").await;
    assert_eq!(body, "updated 5 via PATCH");
}

#[tokio::test]
async fn forms_can_send_put_and_delete() {
    let form = [("content-type", "application/x-www-form-urlencoded")];
    let (status, _, body) = call("POST", "/posts/5", &form, "_method=DELETE").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "deleted 5"));

    let (_, _, body) = call("POST", "/posts/6", &form, "title=New&_method=put").await;
    assert_eq!(body, "updated 6 via PUT");

    // only PUT, PATCH and DELETE can be asked for
    let (status, _, _) = call("POST", "/posts/6", &form, "_method=GET").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn group_middleware_runs_outer_first() {
    let (status, headers, body) = call("GET", "/api/ping", &[], "").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "pong"));
    assert_eq!(headers["x-trail"], "tag");

    let (status, headers, body) = call("GET", "/api/me", &[], "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("Sign in first"));
    assert_eq!(headers["x-trail"], "tag", "the outer group's middleware wraps the inner one");

    let (status, _, body) = call("GET", "/api/me", &[("authorization", "Bearer secret")], "").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, r#"{"user":"demo"}"#));
}

#[tokio::test]
async fn named_routes_build_urls() {
    let _ = App::bare().routes(web).into_router();
    assert_eq!(route("home", ()), "/");
    assert_eq!(route("hello", "Param Singh"), "/hello/Param%20Singh");
    assert_eq!(route("posts.edit", 4), "/posts/4/edit");
    assert_eq!(route("api.me", ()), "/api/me");
    assert_eq!(route("no.such.route", ()), "#");
}

#[test]
fn route_list() {
    let rows = App::bare().routes(web).route_list();
    let row = |path: &str, methods: &str| rows.iter().find(|r| r.path == path && r.methods == methods).cloned();

    let me = row("/api/me", "GET").expect("/api/me listed");
    assert_eq!(me.name.as_deref(), Some("api.me"));
    assert_eq!(me.middleware, ["tag", "needs_token"]);
    assert_eq!(me.action, "app::whoami");

    let update = row("/posts/{post}", "PUT|PATCH").expect("update listed");
    assert_eq!(update.name.as_deref(), Some("posts.update"));
    assert_eq!(update.action, "PostController::update");
    assert_eq!(rows.len(), 13, "the app's 12 and POST /live");
}

#[test]
fn resource_options() {
    struct Photos;
    impl Controller for Photos {}

    let table = rustvel::routing::collect(|| {
        route::resource("/photos", Photos).only(&["index", "show"]);
        route::api_resource("/admin/users", Photos).parameter("id");
    });
    let mut names: Vec<_> = table.names().into_iter().collect();
    names.sort();
    assert_eq!(
        names,
        [
            ("admin.users.destroy".to_string(), "/admin/users/{id}".to_string()),
            ("admin.users.index".into(), "/admin/users".into()),
            ("admin.users.show".into(), "/admin/users/{id}".into()),
            ("admin.users.store".into(), "/admin/users".into()),
            ("admin.users.update".into(), "/admin/users/{id}".into()),
            ("photos.index".into(), "/photos".into()),
            ("photos.show".into(), "/photos/{photo}".into()),
        ]
    );
}

#[test]
#[should_panic(expected = "route name `twice` is used twice")]
fn duplicate_names_stop_the_app() {
    fn routes() {
        route::get("/a", || async { "a" }).name("twice");
        route::get("/b", || async { "b" }).name("twice");
    }
    let _ = App::bare().routes(routes).into_router();
}
