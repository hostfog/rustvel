//! `rustvel types`: TypeScript types for the app's models and Zod schemas for its form requests, written to
//! `resources/js/types/generated.ts`, so the browser and the server agree.
//!
//! Models become interfaces, minus their `hidden` fields:
//!
//! ```rust,ignore
//! #[derive(Model)]
//! #[model(hidden = "password")]
//! pub struct User { pub id: i64, pub name: String, pub password: String, pub email_verified_at: Option<DateTime> }
//! ```
//!
//! ```ts
//! export interface User { id: number; name: string; email_verified_at: string | null; }
//! ```
//!
//! Request structs become schemas with the same rules and messages as the server:
//!
//! ```rust,ignore
//! #[derive(Deserialize, Validate)]
//! pub struct LoginRequest { #[validate("required|email")] pub email: String }
//! ```
//!
//! ```ts
//! export const loginSchema = z.object({ email: z.string().min(1, "The email field is required.").email("...") });
//! ```
//!
//! Rules that need the database (`unique`, `exists`) stay on the server.

use std::fmt::Write;
use std::path::Path;

/// Where the file goes: next to the Next.js app when there is one, else with the Vite pages.
fn output(root: &Path) -> &'static str {
    if root.join("web/next.config.ts").exists() {
        "web/lib/generated.ts"
    } else {
        "resources/js/types/generated.ts"
    }
}

#[derive(Debug, PartialEq)]
struct Field {
    name: String,
    ty: String,
    rules: String,
}

#[derive(Debug, PartialEq)]
struct Struct {
    name: String,
    kind: Kind,
    hidden: Vec<String>,
    fields: Vec<Field>,
}

#[derive(Debug, PartialEq)]
enum Kind {
    Model,
    Request,
}

/// The structs of a Rust source file that derive `Model` or `Validate`.
fn parse(source: &str) -> Vec<Struct> {
    let mut found = Vec::new();
    let mut attrs: Vec<String> = Vec::new();
    let mut lines = source.lines().map(str::trim).peekable();

    while let Some(line) = lines.next() {
        if line.starts_with("#[") {
            attrs.push(line.to_string());
            continue;
        }
        let Some(name) = line.strip_prefix("pub struct ").and_then(|rest| rest.split([' ', '{', '<']).next()) else {
            if !line.is_empty() && !line.starts_with("///") && !line.starts_with("//") {
                attrs.clear();
            }
            continue;
        };
        let derives = attrs.iter().filter(|a| a.starts_with("#[derive(")).cloned().collect::<Vec<_>>().join(" ");
        let kind = if derives.contains("Model") {
            Some(Kind::Model)
        } else if derives.contains("Validate") {
            Some(Kind::Request)
        } else {
            None
        };
        let hidden = attrs
            .iter()
            .find(|a| a.starts_with("#[model("))
            .and_then(|a| a.split("hidden = \"").nth(1))
            .and_then(|rest| rest.split('"').next())
            .map(|list| list.split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect())
            .unwrap_or_default();
        attrs.clear();

        let mut fields = Vec::new();
        let mut rules = String::new();
        for field_line in lines.by_ref() {
            if field_line.starts_with('}') {
                break;
            }
            if let Some(inner) = field_line.strip_prefix("#[validate(\"").and_then(|r| r.strip_suffix("\")]")) {
                rules = inner.to_string();
            } else if let Some(rest) = field_line.strip_prefix("pub ") {
                if let Some((name, ty)) = rest.split_once(':') {
                    fields.push(Field {
                        name: name.trim().to_string(),
                        ty: ty.trim().trim_end_matches(',').trim().to_string(),
                        rules: std::mem::take(&mut rules),
                    });
                }
            }
        }
        if let Some(kind) = kind {
            found.push(Struct { name: name.to_string(), kind, hidden, fields });
        }
    }
    found
}

/// `Option<Vec<i64>>` → (`number[]`, optional).
fn ts_type(ty: &str, known: &[String]) -> (String, bool) {
    let ty = ty.trim();
    if let Some(inner) = ty.strip_prefix("Option<").and_then(|t| t.strip_suffix('>')) {
        return (ts_type(inner, known).0, true);
    }
    if let Some(inner) = ty.strip_prefix("Vec<").and_then(|t| t.strip_suffix('>')) {
        let inner = ts_type(inner, known).0;
        return (if inner.contains(' ') { format!("({inner})[]") } else { format!("{inner}[]") }, false);
    }
    let base = ty.rsplit("::").next().unwrap_or(ty);
    let ts = match base {
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" | "usize" | "f32" | "f64" => {
            "number".to_string()
        }
        "String" | "str" | "DateTime" => "string".to_string(),
        "bool" => "boolean".to_string(),
        "Value" => "unknown".to_string(),
        other if known.iter().any(|k| k == other) => other.to_string(),
        _ => "unknown".to_string(),
    };
    (ts, false)
}

fn words(field: &str) -> String {
    field.replace('_', " ")
}

fn camel(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The Zod expression for one request field.
fn zod_field(field: &Field) -> String {
    let (ts, optional) = ts_type(&field.ty, &[]);
    let attribute = words(&field.name);
    let rules: Vec<(&str, &str)> = field.rules.split('|').map(|r| r.split_once(':').unwrap_or((r, ""))).collect();
    let required = rules.iter().any(|(name, _)| *name == "required");
    let has = |wanted: &str| rules.iter().find(|(name, _)| *name == wanted).map(|(_, arg)| *arg);

    let mut expr = match ts.as_str() {
        "number" => "z.number()".to_string(),
        "boolean" => "z.boolean()".to_string(),
        "string" => "z.string()".to_string(),
        _ => "z.unknown()".to_string(),
    };
    if ts == "string" {
        if required {
            write!(expr, ".min(1, {})", quote(&format!("The {attribute} field is required."))).ok();
        }
        if has("email").is_some() {
            write!(expr, ".email({})", quote(&format!("The {attribute} field must be a valid email address."))).ok();
        }
        if let Some(n) = has("min").and_then(|n| n.parse::<u64>().ok()) {
            write!(expr, ".min({n}, {})", quote(&format!("The {attribute} field must be at least {n} characters.")))
                .ok();
        }
        if let Some(n) = has("max").and_then(|n| n.parse::<u64>().ok()) {
            write!(
                expr,
                ".max({n}, {})",
                quote(&format!("The {attribute} field must not be greater than {n} characters."))
            )
            .ok();
        }
        if let Some(n) = has("digits").and_then(|n| n.parse::<u64>().ok()) {
            write!(expr, ".regex(/^\\d{{{n}}}$/, {})", quote(&format!("The {attribute} field must be {n} digits.")))
                .ok();
        }
    }
    if optional || (!required && ts != "string") {
        expr.push_str(".optional()");
    }
    expr
}

fn emit(structs: &[Struct]) -> String {
    let known: Vec<String> = structs.iter().filter(|s| s.kind == Kind::Model).map(|s| s.name.clone()).collect();
    let mut out = String::from(
        "// Generated by `rustvel types` from src/models and src/requests. Don't edit it: change the Rust, then run\n\
         // `rustvel types` again.\n\nimport { z } from \"zod\";\n",
    );

    for model in structs.iter().filter(|s| s.kind == Kind::Model) {
        write!(out, "\nexport interface {} {{\n", model.name).ok();
        for field in model.fields.iter().filter(|f| !model.hidden.contains(&f.name)) {
            let (ts, optional) = ts_type(&field.ty, &known);
            let ts = if optional { format!("{ts} | null") } else { ts };
            writeln!(out, "  {}: {ts};", field.name).ok();
        }
        out.push_str("}\n");
    }

    for request in structs.iter().filter(|s| s.kind == Kind::Request) {
        let base = request.name.strip_suffix("Request").unwrap_or(&request.name);
        let schema = format!("{}Schema", camel(base));
        write!(out, "\nexport const {schema} = z.object({{\n").ok();
        let mut confirmed = Vec::new();
        for field in &request.fields {
            writeln!(out, "  {}: {},", field.name, zod_field(field)).ok();
            if field.rules.split('|').any(|r| r == "confirmed") {
                writeln!(out, "  {}_confirmation: z.string(),", field.name).ok();
                confirmed.push(field.name.clone());
            }
        }
        if confirmed.is_empty() {
            out.push_str("});\n");
        } else {
            out.push_str("}).superRefine((data, ctx) => {\n");
            for field in &confirmed {
                writeln!(
                    out,
                    "  if (data.{field} !== data.{field}_confirmation) {{\n    ctx.addIssue({{ code: \"custom\", path: [\"{field}\"], message: {} }});\n  }}",
                    quote(&format!("The {} field confirmation does not match.", words(field)))
                )
                .ok();
            }
            out.push_str("});\n");
        }
        writeln!(out, "export type {}Input = z.input<typeof {schema}>;", base).ok();
    }
    out
}

fn read_dir_sources(dir: &Path, into: &mut Vec<Struct>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files {
        if path.is_dir() {
            read_dir_sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            if let Ok(source) = std::fs::read_to_string(&path) {
                into.extend(parse(&source));
            }
        }
    }
}

/// Writes the file; with `--check` it only says whether the file is current (for CI).
pub(crate) fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let mut structs = Vec::new();
    read_dir_sources(&root.join("src/models"), &mut structs);
    read_dir_sources(&root.join("src/requests"), &mut structs);
    if structs.is_empty() {
        return Err("No models or requests found in src/models and src/requests.".into());
    }
    let code = emit(&structs);
    let output = output(root);
    let target = root.join(output);
    if args.iter().any(|a| a == "--check") {
        let current = std::fs::read_to_string(&target).unwrap_or_default();
        return if current == code { Ok(()) } else { Err(format!("{output} is out of date: run `rustvel types`.")) };
    }
    crate::write(&target, &code)?;
    let models = structs.iter().filter(|s| s.kind == Kind::Model).count();
    println!("  Wrote {output}: {models} types and {} schemas.", structs.len() - models);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = r#"
use rustvel::prelude::*;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
#[model(hidden = "password, remember_token")]
pub struct User {
    pub id: i64,
    pub name: String,
    pub password: String,
    pub remember_token: Option<String>,
    pub email_verified_at: Option<DateTime>,
    pub tags: Vec<String>,
    pub settings: Value,
}

pub struct NotAModel {
    pub x: i64,
}
"#;

    const REQUESTS: &str = r#"
#[derive(Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate("required|max:100")]
    pub name: String,
    #[validate("required|email|max:255|unique:users,email")]
    pub email: String,
    #[validate("required|min:8|confirmed")]
    pub password: String,
    #[validate("nullable|boolean")]
    pub remember: Option<bool>,
    #[validate("required|digits:6")]
    pub code: String,
}
"#;

    #[test]
    fn models_lose_their_hidden_fields() {
        let structs = parse(MODEL);
        assert_eq!(structs.len(), 1, "only the struct that derives Model");
        let ts = emit(&structs);
        assert!(ts.contains("export interface User {\n  id: number;\n  name: string;\n  email_verified_at: string | null;\n  tags: string[];\n  settings: unknown;\n}"), "{ts}");
        assert!(!ts.contains("password") && !ts.contains("remember_token"));
    }

    #[test]
    fn requests_become_schemas_with_the_servers_messages() {
        let ts = emit(&parse(REQUESTS));
        assert!(ts.contains("export const registerSchema = z.object({"));
        assert!(ts.contains("name: z.string().min(1, \"The name field is required.\").max(100, \"The name field must not be greater than 100 characters.\"),"), "{ts}");
        assert!(ts.contains(".email(\"The email field must be a valid email address.\").max(255,"));
        assert!(!ts.contains("unique"), "database rules stay on the server");
        assert!(ts.contains("password: z.string().min(1, \"The password field is required.\").min(8, \"The password field must be at least 8 characters.\"),\n  password_confirmation: z.string(),"));
        assert!(ts.contains("remember: z.boolean().optional(),"));
        assert!(ts.contains("code: z.string().min(1, \"The code field is required.\").regex(/^\\d{6}$/, \"The code field must be 6 digits.\"),"));
        assert!(ts.contains("}).superRefine((data, ctx) => {\n  if (data.password !== data.password_confirmation) {"));
        assert!(ts.contains("export type RegisterInput = z.input<typeof registerSchema>;"));
    }

    #[test]
    fn check_notices_a_stale_file() {
        let root = std::env::temp_dir().join(format!("rustvel-types-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src/models")).unwrap();
        std::fs::create_dir_all(root.join("src/requests")).unwrap();
        std::fs::write(root.join("src/models/user.rs"), MODEL).unwrap();
        std::fs::write(root.join("src/requests/mod.rs"), REQUESTS).unwrap();
        assert!(run(&root, &["--check".into()]).is_err(), "nothing written yet");
        run(&root, &[]).unwrap();
        assert!(run(&root, &["--check".into()]).is_ok());
        std::fs::write(root.join("src/requests/mod.rs"), REQUESTS.replace("max:100", "max:50")).unwrap();
        assert!(run(&root, &["--check".into()]).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
