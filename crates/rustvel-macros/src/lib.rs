//! Derive macros for Rustvel. Use them through `rustvel::prelude`.

use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, Data, DeriveInput, Fields, LitStr};

/// Writes `Validate` from `#[validate("...")]` on each field, and `#[messages(...)]` on the struct.
///
/// ```ignore
/// #[derive(Deserialize, Validate)]
/// #[messages(title_required = "Give your post a title.")]
/// struct StorePost {
///     #[validate("required|max:120")]
///     title: String,
///     #[validate("nullable|date")]
///     publish_at: Option<String>,
/// }
/// ```
#[proc_macro_derive(Validate, attributes(validate, messages))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    let Data::Struct(data) = &input.data else {
        return syn::Error::new_spanned(name, "Validate can only be derived for structs").to_compile_error().into();
    };
    let Fields::Named(fields) = &data.fields else {
        return syn::Error::new_spanned(name, "Validate needs named fields").to_compile_error().into();
    };

    let mut rules = Vec::new();
    for field in &fields.named {
        for attr in field.attrs.iter().filter(|a| a.path().is_ident("validate")) {
            match attr.parse_args::<LitStr>() {
                Ok(spec) => {
                    let field_name = field.ident.as_ref().unwrap().to_string();
                    let field_name = field_name.trim_start_matches("r#").to_string();
                    rules.push(quote! { (#field_name, #spec) });
                }
                Err(err) => return err.to_compile_error().into(),
            }
        }
    }

    let mut messages = Vec::new();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("messages")) {
        let parsed = attr.parse_nested_meta(|meta| {
            let key = message_key(&meta.path.get_ident().map(|i| i.to_string()).unwrap_or_default());
            let text: LitStr = meta.value()?.parse()?;
            messages.push(quote! { (#key, #text) });
            Ok(())
        });
        if let Err(err) = parsed {
            return err.to_compile_error().into();
        }
    }

    quote! {
        impl #impl_generics ::rustvel::validate::Validate for #name #ty_generics #where_clause {
            fn rules() -> ::std::vec::Vec<(&'static str, &'static str)> {
                ::std::vec![#(#rules),*]
            }
            fn messages() -> ::std::vec::Vec<(&'static str, &'static str)> {
                ::std::vec![#(#messages),*]
            }
        }
    }
    .into()
}

const RULES_WITH_UNDERSCORES: &[&str] = &[
    "required_without_all",
    "required_with_all",
    "required_without",
    "required_unless",
    "required_with",
    "required_if",
    "prohibited_if",
    "doesnt_start_with",
    "doesnt_end_with",
    "before_or_equal",
    "after_or_equal",
    "digits_between",
    "date_format",
    "multiple_of",
    "mac_address",
    "starts_with",
    "ends_with",
    "hex_color",
    "alpha_num",
    "alpha_dash",
    "not_regex",
    "in_array",
    "not_in",
];

/// `title_required` → `title.required`, `code_alpha_num` → `code.alpha_num`; a bare rule name such as `required`
/// or `alpha_num` stays as it is.
fn message_key(key: &str) -> String {
    if RULES_WITH_UNDERSCORES.contains(&key) {
        return key.to_string();
    }
    // Longest first, so `name_required_with_all` isn't read as the rule `all`.
    let mut rules = RULES_WITH_UNDERSCORES.to_vec();
    rules.sort_by_key(|r| std::cmp::Reverse(r.len()));
    for rule in rules {
        if let Some(field) = key.strip_suffix(rule).and_then(|f| f.strip_suffix('_')).filter(|f| !f.is_empty()) {
            return format!("{field}.{rule}");
        }
    }
    match key.rsplit_once('_') {
        Some((field, rule)) => format!("{field}.{rule}"),
        None => key.to_string(),
    }
}

/// Writes `Model` for a struct: its table, whether it has timestamps, and its key.
///
/// ```ignore
/// #[derive(Model, Serialize, Deserialize)]
/// #[model(table = "blog_posts")]   // optional: by default `BlogPost` → `blog_posts`
/// pub struct BlogPost {
///     pub id: i64,
///     pub title: String,
///     pub created_at: Option<String>,
///     pub updated_at: Option<String>,
/// }
/// ```
#[proc_macro_derive(Model, attributes(model))]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let name = &input.ident;
    let Data::Struct(data) = &input.data else {
        return syn::Error::new_spanned(name, "Model can only be derived for structs").to_compile_error().into();
    };
    let Fields::Named(fields) = &data.fields else {
        return syn::Error::new_spanned(name, "Model needs named fields").to_compile_error().into();
    };

    let mut table = plural(&snake(&name.to_string()));
    let mut key = "id".to_string();
    let mut hidden: Vec<String> = Vec::new();
    let mut appends: Vec<String> = Vec::new();
    let mut own_events = false;
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("model")) {
        let parsed = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("events") {
                own_events = true;
                return Ok(());
            }
            let value: LitStr = meta.value()?.parse()?;
            if meta.path.is_ident("table") {
                table = value.value();
            } else if meta.path.is_ident("key") {
                key = value.value();
            } else if meta.path.is_ident("hidden") {
                hidden = value.value().split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect();
            } else if meta.path.is_ident("appends") {
                appends = value.value().split(',').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect();
            } else {
                return Err(meta.error("expected `table`, `key`, `hidden`, `appends` or `events`"));
            }
            Ok(())
        });
        if let Err(err) = parsed {
            return err.to_compile_error().into();
        }
    }

    let names: Vec<String> = fields.named.iter().filter_map(|f| f.ident.as_ref().map(|i| i.to_string())).collect();
    let timestamps = names.iter().any(|n| n == "created_at") && names.iter().any(|n| n == "updated_at");
    let soft_deletes = names.iter().any(|n| n == "deleted_at");
    let Some(key_ident) = fields.named.iter().filter_map(|f| f.ident.as_ref()).find(|i| *i == &key) else {
        return syn::Error::new_spanned(name, format!("a Model needs a `{key}` field")).to_compile_error().into();
    };

    let events = if own_events {
        quote! {}
    } else {
        quote! { impl ::rustvel::db::Events for #name {} }
    };

    let appended = if appends.is_empty() {
        quote! {}
    } else {
        let methods = appends.iter().map(|a| syn::Ident::new(a, proc_macro2::Span::call_site()));
        quote! {
            fn appends(&self) -> ::rustvel::serde_json::Map<::std::string::String, ::rustvel::serde_json::Value> {
                let mut extra = ::rustvel::serde_json::Map::new();
                #( extra.insert(#appends.to_string(), ::rustvel::serde_json::to_value(self.#methods()).unwrap_or_default()); )*
                extra
            }
        }
    };

    quote! {
        #events

        impl ::rustvel::db::Model for #name {
            const TABLE: &'static str = #table;
            const KEY: &'static str = #key;
            const TIMESTAMPS: bool = #timestamps;
            const SOFT_DELETES: bool = #soft_deletes;
            const HIDDEN: &'static [&'static str] = &[#(#hidden),*];

            fn key(&self) -> i64 {
                self.#key_ident as i64
            }

            #appended
        }
    }
    .into()
}

/// `BlogPost` → `blog_post`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// `post` → `posts`, `category` → `categories`, `box` → `boxes`, `person` → `people`.
fn plural(word: &str) -> String {
    let (stem, last) = word
        .rsplit_once('_')
        .map(|(s, l)| (format!("{s}_"), l.to_string()))
        .unwrap_or((String::new(), word.to_string()));
    let irregular =
        [("person", "people"), ("child", "children"), ("man", "men"), ("woman", "women"), ("mouse", "mice")];
    let plural = if let Some((_, p)) = irregular.iter().find(|(s, _)| *s == last) {
        p.to_string()
    } else if last.ends_with('y') && !last.ends_with("ay") && !last.ends_with("ey") && !last.ends_with("oy") {
        format!("{}ies", &last[..last.len() - 1])
    } else if ["s", "x", "z", "ch", "sh"].iter().any(|e| last.ends_with(e)) {
        format!("{last}es")
    } else {
        format!("{last}s")
    };
    stem + &plural
}

#[cfg(test)]
mod tests {
    use super::{message_key, plural, snake};

    #[test]
    fn message_keys() {
        assert_eq!(message_key("title_required"), "title.required");
        assert_eq!(message_key("publish_at_date"), "publish_at.date");
        assert_eq!(message_key("required"), "required");
        assert_eq!(message_key("alpha_num"), "alpha_num");
        assert_eq!(message_key("date_format"), "date_format");
        assert_eq!(message_key("code_alpha_num"), "code.alpha_num");
        assert_eq!(message_key("born_on_date_format"), "born_on.date_format");
        assert_eq!(message_key("vat_required_with_all"), "vat.required_with_all");
    }

    #[test]
    fn table_names() {
        let table = |n: &str| plural(&snake(n));
        assert_eq!(table("Post"), "posts");
        assert_eq!(table("BlogPost"), "blog_posts");
        assert_eq!(table("Category"), "categories");
        assert_eq!(table("Day"), "days");
        assert_eq!(table("Box"), "boxes");
        assert_eq!(table("Person"), "people");
        assert_eq!(table("SalesPerson"), "sales_people");
    }
}
