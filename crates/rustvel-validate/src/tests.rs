use serde_json::{json, Map, Value};

use super::*;

fn data(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn errors(v: Value, rules: &[(&str, &str)]) -> Errors {
    validate(&data(v), rules).unwrap_err()
}

#[test]
fn required_and_optional() {
    let e =
        errors(json!({"title": "  ", "body": null}), &[("title", "required"), ("body", "required"), ("note", "max:3")]);
    assert_eq!(e.first("title"), Some("The title field is required."));
    assert!(e.has("body"));
    assert!(!e.has("note"), "empty optional fields skip their rules");
}

#[test]
fn sizes_follow_the_type() {
    let e = errors(
        json!({"name": "abcdef", "age": "200", "tags": ["a", "b", "c"]}),
        &[("name", "max:5"), ("age", "integer|max:120"), ("tags", "array|max:2")],
    );
    assert_eq!(e.first("name"), Some("The name field must not be greater than 5 characters."));
    assert_eq!(e.first("age"), Some("The age field must not be greater than 120."));
    assert_eq!(e.first("tags"), Some("The tags field must not have more than 2 items."));
}

#[test]
fn coerces_form_strings() {
    let valid = validate(
        &data(json!({"age": "42", "price": "9.5", "agree": "on", "name": "Param", "extra": "dropped"})),
        &[("age", "integer"), ("price", "numeric"), ("agree", "boolean"), ("name", "string")],
    )
    .unwrap();
    assert_eq!(Value::Object(valid), json!({"age": 42, "price": 9.5, "agree": true, "name": "Param"}));
}

#[test]
fn formats() {
    let e = errors(
        json!({"email": "nope", "site": "ftp://x", "id": "123", "day": "2026-02-30", "ip": "300.1.1.1", "slug": "a b"}),
        &[("email", "email"), ("site", "url"), ("id", "uuid"), ("day", "date"), ("ip", "ip"), ("slug", "alpha_dash")],
    );
    for field in ["email", "site", "id", "day", "ip", "slug"] {
        assert!(e.has(field), "{field} should fail");
    }
    assert!(validate(
        &data(json!({"email": "a@b.co", "site": "https://rustvel.dev", "day": "2028-02-29", "ip": "::1"})),
        &[("email", "email"), ("site", "url"), ("day", "date"), ("ip", "ip")],
    )
    .is_ok());
}

#[test]
fn comparisons() {
    let e = errors(
        json!({"password": "secret1", "password_confirmation": "secret2", "role": "root", "code": "12a"}),
        &[("password", "confirmed"), ("role", "in:admin,editor"), ("code", "digits:3")],
    );
    assert_eq!(e.first("password"), Some("The password field confirmation does not match."));
    assert_eq!(e.first("role"), Some("The selected role is invalid."));
    assert!(e.has("code"));
}

#[test]
fn regex_may_hold_pipes() {
    let rules = [("colour", "required|regex:/^(red|green)$/")];
    assert!(validate(&data(json!({"colour": "red"})), &rules).is_ok());
    assert!(validate(&data(json!({"colour": "blue"})), &rules).is_err());
}

#[test]
fn nested_fields() {
    let e = errors(json!({"address": {"city": ""}}), &[("address.city", "required")]);
    assert_eq!(e.first("address.city"), Some("The city field is required."));
}

#[test]
fn custom_messages() {
    let e = validate_with(
        &data(json!({"title": ""})),
        &[("title", "required"), ("body", "required")],
        &[("title.required", "Give your post a title."), ("required", ":attribute is missing")],
    )
    .unwrap_err();
    assert_eq!(e.first("title"), Some("Give your post a title."));
    assert_eq!(e.first("body"), Some("body is missing"));
}

#[test]
fn into_types() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    struct Signup {
        name: String,
        age: u8,
        newsletter: bool,
    }
    impl Validate for Signup {
        fn rules() -> Vec<(&'static str, &'static str)> {
            vec![("name", "required|max:50"), ("age", "required|integer|min:18"), ("newsletter", "boolean")]
        }
    }
    let ok: Signup = validate_into(&data(json!({"name": "Param", "age": "30", "newsletter": "1"}))).unwrap();
    assert_eq!(ok, Signup { name: "Param".into(), age: 30, newsletter: true });

    let err = validate_into::<Signup>(&data(json!({"name": "Param", "age": "12"}))).unwrap_err();
    assert_eq!(err.first("age"), Some("The age field must be at least 18."));
}

#[test]
fn conditional_and_date_rules() {
    let rules = [
        ("company", "required_if:type,business"),
        ("vat", "required_with:company"),
        ("nickname", "prohibited"),
        ("ends", "date|after:starts"),
        ("born", "date_format:d/m/Y|before:today"),
        ("tags", "array|distinct"),
        ("price", "decimal:2"),
        ("colour", "hex_color"),
    ];
    let e = errors(
        json!({"type": "business", "nickname": "x", "starts": "2026-05-01", "ends": "2026-04-30", "born": "1990-01-01",
               "tags": ["a", "a"], "price": "9.5", "colour": "#12"}),
        &rules,
    );
    for field in ["company", "nickname", "ends", "born", "tags", "price", "colour"] {
        assert!(e.has(field), "{field} should fail");
    }
    assert!(!e.has("vat"), "no company, so no vat needed");
    assert!(validate(
        &data(json!({"type": "person", "starts": "2026-05-01", "ends": "2026-05-02", "born": "01/01/1990",
                     "tags": ["a", "b"], "price": "9.50", "colour": "#ff8800"})),
        &rules,
    )
    .is_ok());
}

#[test]
fn custom_rules() {
    fn uppercase(value: &Value, _: &[String], _: &Map<String, Value>) -> Result<(), String> {
        let text = value.as_str().unwrap_or_default();
        if text == text.to_uppercase() {
            Ok(())
        } else {
            Err("The :attribute must be uppercase.".into())
        }
    }
    fn divisible_by(value: &Value, args: &[String], _: &Map<String, Value>) -> Result<(), String> {
        let n: i64 = value.as_str().and_then(|s| s.parse().ok()).or(value.as_i64()).unwrap_or(0);
        let by: i64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(1);
        if n % by == 0 {
            Ok(())
        } else {
            Err(format!("The :attribute must be divisible by {by}."))
        }
    }
    crate::rule("uppercase", uppercase);
    crate::rule("divisible_by", divisible_by);
    let rules = [("code", "required|uppercase"), ("count", "divisible_by:3")];
    let errors = validate(&data(json!({ "code": "abc", "count": "4" })), &rules).unwrap_err();
    assert_eq!(errors.first("code"), Some("The code must be uppercase."));
    assert_eq!(errors.first("count"), Some("The count must be divisible by 3."));
    assert!(validate(&data(json!({ "code": "ABC", "count": "9" })), &rules).is_ok());
}

#[test]
fn values_placeholder_lists_every_argument() {
    let e = errors(json!({"code": "zz"}), &[("code", "starts_with:ab,cd")]);
    assert_eq!(e.first("code"), Some("The code field must start with one of the following: ab, cd."));
}

#[test]
fn date_with_non_ascii_digits_fails_without_panicking() {
    let e = errors(json!({"day": "٢٠٢٦-٠١-٠١"}), &[("day", "date")]);
    assert!(e.has("day"));
}

#[test]
fn numeric_rejects_nan_and_infinity() {
    for text in ["NaN", "inf", "-infinity"] {
        let e = errors(json!({ "price": text }), &[("price", "numeric")]);
        assert!(e.has("price"), "{text} should fail");
    }
}

#[test]
fn blank_numbers_and_impossible_times() {
    let valid = validate(
        &data(json!({"rating": "", "age": "  "})),
        &[("rating", "nullable|integer|between:1,5"), ("age", "integer")],
    )
    .unwrap();
    assert_eq!(valid["rating"], Value::Null);
    assert_eq!(valid["age"], Value::Null);
    assert!(errors(json!({"at": "2026-01-01 99:99:99"}), &[("at", "date")]).has("at"));
    assert!(errors(json!({"at": "2026-01-01T24:00"}), &[("at", "date")]).has("at"));
    assert!(validate(&data(json!({"at": "2026-01-01T23:59:59"})), &[("at", "date")]).is_ok());
}

#[test]
fn nested_rules_keep_only_their_fields() {
    let input = json!({"address": {"city": "Leeds", "zip": "LS1", "role": "admin"}});
    let valid = validate(&data(input), &[("address.city", "required"), ("address.zip", "max:9")]).unwrap();
    assert_eq!(Value::Object(valid), json!({"address": {"city": "Leeds", "zip": "LS1"}}));
}

#[test]
fn image_needs_an_image_extension() {
    let file = |ext: &str| json!({"avatar": {"_file": true, "name": format!("x.{ext}"), "size": 10, "mime": "image/png", "extension": ext}});
    assert!(validate(&data(file("png")), &[("avatar", "image")]).is_ok());
    assert!(errors(file("html"), &[("avatar", "image")]).has("avatar"));
    assert!(errors(file("svg"), &[("avatar", "image")]).has("avatar"));
}
