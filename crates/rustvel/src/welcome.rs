use axum::response::Html;

/// The page a new app shows at `/` until you replace it.
pub async fn welcome() -> Html<String> {
    let name: String = rustvel_core::config::get_or("app.name", "Rustvel".to_string());
    let name = name.replace('&', "&amp;").replace('<', "&lt;");
    Html(format!(
        r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name}</title>
<style>
  body {{ font-family: system-ui, sans-serif; margin: 0; min-height: 100vh; display: grid; place-items: center;
         background: #fafaf9; color: #1c1917; }}
  @media (prefers-color-scheme: dark) {{ body {{ background: #1c1917; color: #f5f5f4; }} }}
  main {{ text-align: center; padding: 24px; }}
  h1 {{ font-size: 40px; font-weight: 600; margin: 0 0 8px; }}
  p {{ color: #78716c; margin: 0 0 24px; }}
  code {{ font-size: 14px; padding: 4px 10px; border-radius: 6px; background: rgba(120,113,108,.15); }}
  small {{ display: block; margin-top: 32px; color: #a8a29e; }}
</style>
<main>
  <h1>{name}</h1>
  <p>Your app is running. Edit <code>routes/web.rs</code> to begin.</p>
  <code>cargo run -- route:list</code>
  <small>Rustvel {version}</small>
</main>
"#,
        version = crate::VERSION
    ))
}
