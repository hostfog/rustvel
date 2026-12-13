//! Template shorthand, turned into Jinja as templates load.
//!
//! | You write                                  | It becomes                                            |
//! |--------------------------------------------|-------------------------------------------------------|
//! | `<x-alert type="error" :user="user">…</x-alert>` | `{% call component("alert", type="error", user=user) %}…{% endcall %}` |
//! | `<x-avatar :user="user" />`                | `{{ component("avatar", user=user) }}`                |
//! | `<x-slot:title>…</x-slot>`                 | a named slot, `title` in the component                |
//! | `@csrf`, `@method("PUT")`                  | the hidden fields                                     |
//! | `@push("scripts")` … `@endpush`            | content for `@stack("scripts")`, wherever it is       |
//! | `@can("update-post", post)` … `@endcan`    | `{% if can("update-post", post) %}` … `{% endif %}`   |
//! | `@auth` / `@guest` … `@endauth` / `@endguest` | checks on the signed-in user                       |
//! | `@error("title")` … `@enderror`            | shown when the field has an error, with `message` set |
//! | `@vite(["resources/js/app.js"])`           | the Vite tags                                         |
//! | `@if($a)`, `@elseif`, `@else`, `@endif`, `@unless` | conditions                                     |
//! | `@foreach($posts as $post)`, `@forelse` … `@empty` … `@endforelse` | loops; `$key => $value` works too |
//! | `@isset($x)`, `@empty($x)`                 | defined and empty checks                              |
//! | `@extends`, `@section`, `@yield`, `@include` | layouts and partials                                |
//! | `@json($x)`, `@lang("key")`, `@checked`, `@selected`, `@disabled` | small helpers                 |
//! | `@feature("new-ui")` … `@endfeature`       | feature flags                                         |
//! | `{{ $post->title }}`, `{!! $html !!}`      | Short output: `$` and `->` are understood             |
//!
//! Plain Jinja keeps working alongside all of it.

use std::sync::OnceLock;

use regex::{Captures, Regex};

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

pub(crate) fn compile(source: &str) -> String {
    if !source.contains("<x-") && !source.contains('@') && !source.contains('$') && !source.contains("{!!") {
        return source.to_string();
    }
    echoes(&directives(&components(source)))
}

/// `{!! x !!}` → `{{ x|safe }}`, and shorthand expressions inside `{{ }}`.
fn echoes(source: &str) -> String {
    static RAW: OnceLock<Regex> = OnceLock::new();
    static ECHO: OnceLock<Regex> = OnceLock::new();
    let out = re(&RAW, r"\{!!\s*(.+?)\s*!!\}")
        .replace_all(source, |c: &Captures| format!("{{{{ ({})|safe }}}}", expr(&c[1])));
    re(&ECHO, r"\{\{(.+?)\}\}")
        .replace_all(&out, |c: &Captures| {
            let inner = &c[1];
            if inner.contains('$') || inner.contains("->") {
                format!("{{{{ {} }}}}", expr(inner.trim()))
            } else {
                c[0].to_string()
            }
        })
        .into_owned()
}

/// A shorthand expression as Jinja: `$post->title` → `post.title`, `&&` → `and`, `!$x` → `not x`.
/// Text inside quotes is left alone.
pub(crate) fn expr(source: &str) -> String {
    let mut out = String::new();
    let mut chars = source.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        let next = chars.peek().copied();
        match (c, next) {
            ('"' | '\'', _) => {
                quote = Some(c);
                out.push(c);
            }
            ('$', _) => {}
            ('-', Some('>')) => {
                chars.next();
                out.push('.');
            }
            ('&', Some('&')) => {
                chars.next();
                out.push_str(" and ");
            }
            ('|', Some('|')) => {
                chars.next();
                out.push_str(" or ");
            }
            ('=', Some('=')) => {
                chars.next();
                if chars.peek() == Some(&'=') {
                    chars.next();
                }
                out.push_str("==");
            }
            ('!', Some('=')) => {
                chars.next();
                if chars.peek() == Some(&'=') {
                    chars.next();
                }
                out.push_str("!=");
            }
            ('!', _) => out.push_str("not "),
            _ => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `posts.index` or `"posts.index"` → `"posts/index.html"`.
fn view_file(arg: &str) -> String {
    let name = arg.trim().trim_matches(['"', '\'']);
    if name.ends_with(".html") || name.ends_with(".txt") {
        format!("\"{name}\"")
    } else {
        format!("\"{}.html\"", name.replace('.', "/"))
    }
}

/// Splits `(a, "b, c", d)` at the top-level commas, without the parentheses.
fn split_args(args: &str) -> Vec<String> {
    let inner = &args[1..args.len() - 1];
    let mut parts = Vec::new();
    let (mut depth, mut quote, mut current) = (0, None::<char>, String::new());
    for c in inner.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(std::mem::take(&mut current).trim().to_string());
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

/// `$posts as $post` → `post in posts`; `$items as $key => $value` → `key, value in items|items`.
fn loop_head(args: &str) -> Option<String> {
    let inner = expr(&args[1..args.len() - 1]);
    let (list, vars) = inner.split_once(" as ")?;
    Some(match vars.split_once("=>") {
        Some((key, value)) => format!("{}, {} in ({})|items", key.trim(), value.trim(), list.trim()),
        None => format!("{} in {}", vars.trim(), list.trim()),
    })
}

fn components(source: &str) -> String {
    static SLOT_OPEN: OnceLock<Regex> = OnceLock::new();
    static SLOT_NAMED: OnceLock<Regex> = OnceLock::new();
    static TAG: OnceLock<Regex> = OnceLock::new();
    static CLOSE: OnceLock<Regex> = OnceLock::new();

    let out = re(&SLOT_OPEN, r"<x-slot:([\w-]+)\s*>")
        .replace_all(source, |c: &Captures| format!("{{% filter slot(\"{}\") %}}", c[1].replace('-', "_")));
    let out = re(&SLOT_NAMED, r#"<x-slot\s+name="([\w-]+)"\s*>"#)
        .replace_all(&out, |c: &Captures| format!("{{% filter slot(\"{}\") %}}", c[1].replace('-', "_")));
    let out = out.replace("</x-slot>", "{% endfilter %}");

    let out = re(&TAG, r#"<x-([\w\-.]+)((?:\s+:?[\w\-:.]+(?:\s*=\s*"[^"]*")?)*)\s*(/?)>"#).replace_all(
        &out,
        |c: &Captures| {
            let call = format!("component(\"{}\"{})", &c[1], arguments(&c[2]));
            if &c[3] == "/" {
                format!("{{{{ {call} }}}}")
            } else {
                format!("{{% call {call} %}}")
            }
        },
    );
    re(&CLOSE, r"</x-[\w\-.]+\s*>").replace_all(&out, "{% endcall %}").into_owned()
}

/// ` type="error" :user="user" disabled` → `, type="error", user=user, disabled=true`.
fn arguments(attrs: &str) -> String {
    static ATTR: OnceLock<Regex> = OnceLock::new();
    let mut out = String::new();
    for c in re(&ATTR, r#"(:?)([\w\-:.]+)(?:\s*=\s*"([^"]*)")?"#).captures_iter(attrs) {
        let name = c[2].replace(['-', ':', '.'], "_");
        let value = match (c.get(3), &c[1]) {
            (None, _) => "true".to_string(),
            (Some(v), ":") => v.as_str().to_string(),
            (Some(v), _) => format!("\"{}\"", v.as_str().replace('\\', "\\\\")),
        };
        out.push_str(&format!(", {name}={value}"));
    }
    out
}

fn directives(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find('@') {
        let before = &rest[..at];
        out.push_str(before);
        let boundary = before.chars().last().is_none_or(|c| c.is_whitespace() || c == '>' || c == '}');
        let after = &rest[at + 1..];
        let word: String = after.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        let tail = &after[word.len()..];
        let args = if tail.starts_with('(') { balanced(tail) } else { None };

        let e = |a: &str| expr(&a[1..a.len() - 1]);
        let replaced = if boundary {
            match (word.as_str(), args) {
                ("if", Some(a)) => Some(format!("{{% if {} %}}", e(a))),
                ("elseif", Some(a)) => Some(format!("{{% elif {} %}}", e(a))),
                ("else", None) => Some("{% else %}".to_string()),
                ("unless", Some(a)) => Some(format!("{{% if not ({}) %}}", e(a))),
                ("endif" | "endunless" | "endisset" | "endempty" | "endfeature", None) => {
                    Some("{% endif %}".to_string())
                }
                ("foreach" | "forelse", Some(a)) => loop_head(a).map(|head| format!("{{% for {head} %}}")),
                ("empty", None) => Some("{% else %}".to_string()),
                ("empty", Some(a)) => Some(format!("{{% if not ({}) %}}", e(a))),
                ("endforeach" | "endforelse", None) => Some("{% endfor %}".to_string()),
                ("isset", Some(a)) => Some(format!("{{% if ({0}) is defined and ({0}) is not none %}}", e(a))),
                ("extends", Some(a)) => Some(format!("{{% extends {} %}}", view_file(&a[1..a.len() - 1]))),
                ("include", Some(a)) => split_args(a).first().map(|v| format!("{{% include {} %}}", view_file(v))),
                ("section", Some(a)) => {
                    let parts = split_args(a);
                    parts.first().map(|name| {
                        let name = name.trim_matches(['"', '\'']);
                        match parts.get(1) {
                            Some(value) => format!("{{% block {name} %}}{{{{ {} }}}}{{% endblock %}}", expr(value)),
                            None => format!("{{% block {name} %}}"),
                        }
                    })
                }
                ("endsection" | "stop" | "show", None) => Some("{% endblock %}".to_string()),
                ("yield", Some(a)) => {
                    let parts = split_args(a);
                    parts.first().map(|name| {
                        let name = name.trim_matches(['"', '\'']);
                        let default = parts.get(1).map(|d| format!("{{{{ {} }}}}", expr(d))).unwrap_or_default();
                        format!("{{% block {name} %}}{default}{{% endblock %}}")
                    })
                }
                ("json", Some(a)) => Some(format!("{{{{ ({})|tojson }}}}", e(a))),
                ("lang", Some(a)) => Some(format!("{{{{ __{a} }}}}")),
                ("checked" | "selected" | "disabled" | "required" | "readonly", Some(a)) => {
                    Some(format!("{{% if {} %}}{word}{{% endif %}}", e(a)))
                }
                ("feature", Some(a)) => Some(format!("{{% if feature{a} %}}")),
                ("csrf", None) => Some("{{ csrf_field() }}".to_string()),
                ("method", Some(a)) => Some(format!("{{{{ method_field{a} }}}}")),
                ("stack", Some(a)) => Some(format!("{{{{ stack{a} }}}}")),
                ("vite", Some(a)) => Some(format!("{{{{ vite{a} }}}}")),
                ("push", Some(a)) => Some(format!("{{% filter push{a} %}}")),
                ("endpush", None) => Some("{% endfilter %}".to_string()),
                ("can", Some(a)) => Some(format!("{{% if can{a} %}}")),
                ("cannot", Some(a)) => Some(format!("{{% if not can{a} %}}")),
                ("error", Some(a)) => Some(format!("{{% if error{a} %}}{{% set message = error{a} %}}")),
                ("auth", None) => Some("{% if auth_check() %}".to_string()),
                ("guest", None) => Some("{% if not auth_check() %}".to_string()),
                ("endcan" | "endcannot" | "enderror" | "endauth" | "endguest", None) => Some("{% endif %}".to_string()),
                _ => None,
            }
        } else {
            None
        };

        match replaced {
            Some(text) => {
                out.push_str(&text);
                let used = word.len() + args.map_or(0, str::len);
                rest = &after[used..];
            }
            None => {
                out.push('@');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The parenthesised arguments at the start of `text`, quotes respected: `("a)", b)`.
fn balanced(text: &str) -> Option<&str> {
    let mut depth = 0;
    let mut quote: Option<char> = None;
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::compile;

    #[test]
    fn components_and_directives() {
        assert_eq!(
            compile(r#"<x-alert type="error" :user="user" dismissible>Hi <x-icon name="x" /></x-alert>"#),
            r#"{% call component("alert", type="error", user=user, dismissible=true) %}Hi {{ component("icon", name="x") }}{% endcall %}"#
        );
        assert_eq!(compile("<x-slot:title>T</x-slot>"), r#"{% filter slot("title") %}T{% endfilter %}"#);
        assert_eq!(
            compile("<form>@csrf @method(\"PUT\")</form>"),
            "<form>{{ csrf_field() }} {{ method_field(\"PUT\") }}</form>"
        );
        assert_eq!(compile("@can(\"edit-post\", post) x @endcan"), "{% if can(\"edit-post\", post) %} x {% endif %}");
        assert_eq!(compile("mail param@example.com"), "mail param@example.com", "emails stay");
        assert_eq!(compile("@push('js')<script>@endpush"), "{% filter push('js') %}<script>{% endfilter %}");
        assert_eq!(compile("@unknown(1)"), "@unknown(1)");
    }

    #[test]
    fn control_flow_shorthand() {
        assert_eq!(
            compile("@foreach($posts as $post)<li>{{ $post->title }}</li>@endforeach"),
            "{% for post in posts %}<li>{{ post.title }}</li>{% endfor %}"
        );
        assert_eq!(compile("@foreach($m as $k => $v) x @endforeach"), "{% for k, v in (m)|items %} x {% endfor %}");
        assert_eq!(
            compile("@forelse($users as $u) a @empty none @endforelse"),
            "{% for u in users %} a {% else %} none {% endfor %}"
        );
        assert_eq!(
            compile("@if($a && !$b->done) x @elseif($c === 'a&&b') y @else z @endif"),
            "{% if a and not b.done %} x {% elif c == 'a&&b' %} y {% else %} z {% endif %}"
        );
        assert_eq!(compile("@extends('layouts.app')"), "{% extends \"layouts/app.html\" %}");
        assert_eq!(compile("@section('title', 'Posts')"), "{% block title %}{{ 'Posts' }}{% endblock %}");
        assert_eq!(compile("@section('content') x @endsection"), "{% block content %} x {% endblock %}");
        assert_eq!(compile("@yield('content')"), "{% block content %}{% endblock %}");
        assert_eq!(compile("@include('partials.nav')"), "{% include \"partials/nav.html\" %}");
        assert_eq!(compile("{!! $html !!}"), "{{ (html)|safe }}");
        assert_eq!(compile("<input @checked($on)>"), "<input {% if on %}checked{% endif %}>");
        assert_eq!(compile("{{ price }} costs $5"), "{{ price }} costs $5", "text outside tags is left alone");
    }
}
