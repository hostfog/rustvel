use rustvel::prelude::*;

pub async fn hello(req: Request) -> Result {
    let name = req.param("name").unwrap_or("world");
    text(format!("Hello, {name}!"))
}

pub async fn ping() -> Result {
    json(json_value!({ "ok": true, "app": config::<String>("app.name") }))
}

pub async fn me() -> Result {
    json(json_value!({ "user": "demo" }))
}
