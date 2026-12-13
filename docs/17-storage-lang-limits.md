# Storage, translations, rate limits and maintenance

## File storage

Disk methods are async:

```rust
let disk = storage::disk("public");                      // storage/app/public, served at /storage
disk.put("avatars/1.png", &bytes).await?;
let url = disk.url("avatars/1.png");                     // Some("/storage/avatars/1.png")

let local = storage::local();                            // storage/app, not served
local.put("exports/report.csv", csv).await?;
local.get("exports/report.csv").await?;
local.exists("exports/report.csv").await;
local.size("exports/report.csv").await?;
local.files("exports").await?;
local.delete("exports/report.csv").await?;
```

Paths with `..` or a leading `/` are refused. Files in `public/` are served as they are (CSS, images, `robots.txt`).

### S3 and S3-compatible storage

Add a disk to `config/filesystems.toml`:

```toml
[disks.s3]
driver = "s3"
key = "${AWS_ACCESS_KEY_ID:}"
secret = "${AWS_SECRET_ACCESS_KEY:}"
region = "${AWS_DEFAULT_REGION:us-east-1}"
bucket = "${AWS_BUCKET:}"
endpoint = "${AWS_ENDPOINT:}"   # empty for AWS; set for Cloudflare R2, MinIO, DigitalOcean Spaces
url = "${AWS_URL:}"             # public base URL, if the bucket is public
path_style = false              # true for MinIO
```

```rust
let s3 = storage::disk("s3");
s3.put("invoices/42.pdf", &pdf).await?;
let link = s3.temporary_url("invoices/42.pdf", 300)?;   // works for 5 minutes, bucket stays private
```

Requests are signed with AWS Signature Version 4, checked against AWS's own published examples. Set `filesystems.default = "s3"` and use `storage::default_disk()` to switch without changing code.

## Translations

`lang/en.toml`:

```toml
[messages]
welcome = "Welcome back, :name!"
```

```rust
__("messages.welcome", &[("name", "Param")])    // "Welcome back, Param!"
lang::set_locale("fr");                          // this visitor
```

In views: `{{ __('messages.welcome') }}`. A key missing in the visitor's language falls back to `app.fallback_locale`, then to the key itself.

## Rate limiting

```rust
route::post("/login", login).middleware(throttle(5, 1));        // 5 a minute
route::prefix("/api").middleware(throttle(60, 1)).group(|| { ... });
```

Limits are per signed-in user, or per IP for guests, and per route. Over the limit: 429 with `Retry-After`. Responses carry `X-RateLimit-Limit` and `X-RateLimit-Remaining`. Use the file cache store when you run more than one process.

## Maintenance mode

```sh
rustvel down --secret let-me-in     # everyone gets 503
rustvel up
```

Visit `/?secret=let-me-in` once to use the site while it's down.

## Plurals

Put the forms in one line, separated by `|`:

```toml
[blog]
comments = "{0} No comments|{1} One comment|[2,*] :count comments"
apples = "apple|apples"
```

```rust
trans_choice("blog.comments", 3, &[])   // "3 comments"
```

In templates: `{{ trans_choice("blog.comments", post.comments) }}`. `{n}` matches one number, `[a,b]` a range
(`*` for open-ended), and plain forms are singular then plural.

## JSON translations

`lang/es.json` holds sentences keyed by the English text:

```json
{ "Welcome back!": "¡Bienvenido de nuevo!", "Hello, :name": "Hola, :name" }
```

`__("Welcome back!", &[])` returns the Spanish when the locale is `es`, and the English when there's no
translation. Placeholders follow the case they're written in: `:name`, `:Name`, `:NAME`. In templates,
replacements are a map: `{{ __("Hello, :name", {"name": user.name}) }}`.
