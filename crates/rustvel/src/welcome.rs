use axum::response::Html;

/// The page a new app shows at `/` until you replace it: a short, centred start page in `welcome.html`, with the
/// app's name filled in.
pub async fn welcome() -> Html<String> {
    let name: String = rustvel_core::config::get_or("app.name", "Rustvel".to_string());
    let name = name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    Html(include_str!("welcome.html").replace("__NAME__", &name))
}
