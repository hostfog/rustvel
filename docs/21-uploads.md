# File uploads

Forms that send files use `enctype="multipart/form-data"`:

```html
<form method="post" action="{{ route('photos.store') }}" enctype="multipart/form-data">
  {{ csrf_field() }}
  <input name="title" value="{{ old('title') }}">
  <input type="file" name="photo" accept="image/*">
  {% if error('photo') %}<p class="error">{{ error('photo') }}</p>{% endif %}
  <button>Upload</button>
</form>
```

```rust
pub async fn store(req: Request) -> Result {
    req.validate_with(&[("title", "required|max:120"), ("photo", "required|image|mimes:jpg,png,webp|max:4096")]).await?;
    let photo = req.file("photo").expect("validated");
    let path = photo.store("public", "photos").await?;          // "photos/Xk3...9.png", a random name
    Photo::create(json_value!({ "title": req.input("title"), "path": path })).await?;
    redirect(route("photos.index", ())).with("status", "Uploaded.")
}
```

## The uploaded file

```rust
let file = req.file("photo");               // Option<&UploadedFile>
let all = req.files("photos");              // for <input name="photos[]" multiple>
req.has_file("photo");

file.name;              // the name on the visitor's computer: never use it as a path
file.content_type;      // "image/png"
file.size();            // bytes
file.extension();       // "png", lowercase, letters and digits only
file.is_image();
file.bytes;             // the contents
file.store("s3", "photos").await?;          // any disk, random name
file.store_as("public", "avatars/7.png").await?;
```

Text fields of the same form come through `req.input` and `req.all` as usual.

## Rules for files

| Rule | Passes when |
|---|---|
| `file` | a file was sent |
| `image` | its type is `image/*` (not SVG, which can carry scripts) |
| `mimes:jpg,png,pdf` | its extension is one of these (`jpg` also allows `jpeg`) |
| `mimetypes:image/png,video/*` | its content type matches |
| `max:2048`, `min:10`, `size:`, `between:` | its size in kilobytes |

In a `#[derive(Validate)]` form, give the field the type `FileInfo` (name, size, mime, extension) and take the file itself with `req.file`.

## Size limit

Requests larger than `app.body_limit` (10 MB by default) get a 413. Raise it in `config/app.toml` for bigger uploads, and in nginx (`client_max_body_size`) if it's in front.
