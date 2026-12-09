//! Markdown mail: the body rendered into a simple layout that reads well in every mail client.
//!
//! A link titled `"button"` becomes a button: `[View invoice](https://example.com/invoices/7 "button")`.

use pulldown_cmark::{html, Options, Parser};

pub fn markdown_to_html(markdown: &str) -> String {
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(markdown, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH));
    out.replace(
        " title=\"button\"",
        " style=\"display:inline-block;background:#e8590c;color:#fff;padding:10px 22px;border-radius:6px;text-decoration:none;font-weight:600\"",
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn layout(subject: &str, body: &str) -> String {
    let app = rustvel_core::config::get_or("app.name", "Rustvel".to_string());
    let url = rustvel_core::config::get_or("app.url", String::new());
    let year = rustvel_core::time::now().get(..4).unwrap_or("").to_string();
    format!(
        r#"<!doctype html>
<html>
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>{subject}</title></head>
<body style="margin:0;background:#f4f4f5;font-family:-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;color:#27272a">
<table width="100%" cellpadding="0" cellspacing="0" role="presentation" style="background:#f4f4f5"><tr><td align="center" style="padding:32px 16px">
<table width="100%" cellpadding="0" cellspacing="0" role="presentation" style="max-width:570px">
<tr><td align="center" style="padding-bottom:20px;font-size:18px;font-weight:700"><a href="{url}" style="color:#27272a;text-decoration:none">{app}</a></td></tr>
<tr><td style="background:#fff;border-radius:8px;padding:32px;font-size:15px;line-height:1.6">{body}</td></tr>
<tr><td align="center" style="padding-top:20px;font-size:12px;color:#a1a1aa">&copy; {year} {app}</td></tr>
</table></td></tr></table>
</body>
</html>"#,
        subject = escape(subject),
        app = escape(&app),
    )
}
