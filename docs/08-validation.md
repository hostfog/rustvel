# Validation

## Form requests

Describe the form once, with rules on each field:

```rust
#[derive(Deserialize, Serialize, Validate)]
#[messages(title_required = "Give your post a title.")]
pub struct StorePost {
    #[validate("required|max:120")]
    pub title: String,
    #[validate("nullable|string")]
    pub body: Option<String>,
    #[validate("nullable|integer|between:1,5")]
    pub rating: Option<u8>,
}

let post: StorePost = req.validate().await?;
```

When the input fails, a browser goes back to the form with the errors and its old input in the session; an API client gets a 422:

```json
{ "message": "The title field is required.", "errors": { "title": ["The title field is required."] } }
```

`integer`, `numeric` and `boolean` fields arrive from forms as text and are turned into real numbers and booleans before your struct is built. Passwords are never sent back to the form.

## Rules given inline

```rust
let data = req.validate_with(&[("email", "required|email"), ("age", "nullable|integer|min:18")]).await?;
let email = data["email"].as_str().unwrap_or_default();
```

## Rules

| Rule | Passes when |
|---|---|
| `required` | present and not empty |
| `nullable`, `sometimes` | may be missing or empty (empty optional fields skip their other rules anyway) |
| `accepted` | yes, on, 1 or true (terms checkboxes) |
| `string`, `integer`, `numeric`, `boolean`, `array` | of that type |
| `email`, `url`, `uuid`, `ip`, `json` | that format |
| `date` | `YYYY-MM-DD`, optionally with a time; a real calendar date |
| `alpha`, `alpha_num`, `alpha_dash`, `lowercase`, `uppercase` | those characters |
| `min:n`, `max:n`, `size:n`, `between:a,b` | characters for text, the value for numbers, items for arrays |
| `gt:n`, `gte:n`, `lt:n`, `lte:n` | compared with a number |
| `digits:n`, `digits_between:a,b` | that many digits |
| `in:a,b,c`, `not_in:a,b` | one of / none of the values |
| `starts_with:a,b`, `ends_with:a,b` | text |
| `same:field`, `different:field` | equal to / different from another field |
| `confirmed` | `field_confirmation` matches |
| `regex:/pattern/`, `not_regex:/pattern/` | matches; write it last, as a pattern may contain `|` |
| `unique:table,column` | no row has this value (`unique:users,email`) |
| `unique:table,column,id` | the same, ignoring the row with this id: for edit forms, built at runtime with `format!` |
| `exists:table,column` | a row has this value (`exists:categories,id`) |

Nested input is reached with dots: `("address.city", "required")`.

## Messages

`#[messages(...)]` on the struct takes `field_rule = "..."` or `rule = "..."`. `:attribute`, `:min`, `:max`, `:other` and `:values` are filled in. Inline rules take messages with `rustvel::validate::validate_with(&data, &rules, &messages)`.

## Showing errors

```html
<input name="title" value="{{ old('title') }}">
{% if error('title') %}<p class="error">{{ error('title') }}</p>{% endif %}
```

`errors()` gives every message, by field.

`unique` and `exists` run after the other rules pass, one query each. For an edit form:

```rust
let rule = format!("required|email|unique:users,email,{}", user.id);
req.validate_with(&[("email", rule.as_str())]).await?;
```

## Checks the rules can't express

```rust
if User::query().where_("email", &input.email).exists().await? {
    return Err(Error::invalid("email", "That email is taken."));
}
```

## Rules of your own

```rust
fn uppercase(value: &Value, _args: &[String], _data: &Map<String, Value>) -> Result<(), String> {
    match value.as_str() {
        Some(text) if text == text.to_uppercase() => Ok(()),
        _ => Err("The :attribute must be uppercase.".into()),
    }
}

// at boot
validate::rule("uppercase", uppercase);

// then, like any rule, with arguments after a colon when it takes some
req.validate_with(&[("code", "required|uppercase")]).await?;
```

`rustvel make:rule Uppercase` writes one.
