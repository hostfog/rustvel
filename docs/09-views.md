# Views

Views are Jinja templates in `views/`, with layouts, includes, loops and auto-escaping. `posts.index` is `views/posts/index.html`.

```rust
view("posts.index", context! { posts, title => "All posts" })
```

```jinja
{% extends "layouts/app.html" %}

{% block title %}{{ title }}{% endblock %}

{% block content %}
  {% for post in posts.data %}
    <article>
      <h2><a href="{{ route('posts.show', post.id) }}">{{ post.title }}</a></h2>
      {% include "posts/_meta.html" %}
    </article>
  {% else %}
    <p>No posts yet.</p>
  {% endfor %}
{% endblock %}
```

Everything printed with `{{ }}` is escaped. Templates reload on every request while `app.debug` is on.

## Helpers in every view

| Helper | Gives |
|---|---|
| `csrf_field()` | the hidden `_token` input for a form |
| `csrf_token()` | the token itself (for a meta tag) |
| `method_field('PUT')` | the hidden `_method` input |
| `old('title', 'default')` | the value from the form that failed validation |
| `error('title')`, `errors()` | validation messages |
| `session('status')` | a session or flash value |
| `route('posts.show', id)` | a named route's URL |
| `url('/path')`, `asset('css/app.css')` | full and asset URLs |
| `config('app.name')` | a config value |
| `__('auth.failed')` | a translation |
| `auth_check()`, `auth_id()` | whether someone is signed in, and who |

## Sharing data and adding helpers

At boot:

```rust
rustvel::view::share("company", "HostFog Ltd");
rustvel::view::function("money", |args| {
    let pence = args.first().and_then(|v| i64::try_from(v.clone()).ok()).unwrap_or(0);
    format!("£{}.{:02}", pence / 100, pence % 100).into()
});
```

## Rendering to text

For mail bodies: `rustvel::view::render("emails.welcome", context! { name })?`. Files ending `.txt` aren't HTML-escaped.

## Components and slots

A component is a template in `views/components/`. Use it with an `<x-...>` tag:

```html
<!-- views/components/alert.html -->
<div class="alert alert-{{ type }}" {{ attributes }}>
  {% if title %}<strong>{{ title }}</strong>{% endif %}
  {{ slot }}
</div>
```

```html
<x-alert type="error" :count="errors|length">
  <x-slot:title>Something went wrong</x-slot>
  Please check the form.
</x-alert>

<x-avatar :user="user" />
```

- `name="text"` passes text; `:name="expression"` passes a value from the template (`:user="user"`).
- An attribute with no value is `true`: `<x-button disabled>`.
- The body is `slot`; `<x-slot:name>` fills a named slot.
- `attributes` holds every text attribute, ready to put on a tag.
- A component only sees what it's given. `rustvel make:component Alert` writes one.

## Stacks

Push from any template, and the stack fills in where the layout asks for it, even above the push:

```html
<!-- views/layouts/app.html -->
<head>@stack("head")</head>
<body>{% block content %}{% endblock %} @stack("scripts")</body>

<!-- a page -->
@push("scripts")<script src="/js/chart.js"></script>@endpush
```

## Template shorthand

Templates can use these alongside Jinja:

| Shorthand | Does |
|---|---|
| `@csrf` | the hidden CSRF field |
| `@method("PUT")` | the hidden method field |
| `@can("update-post", post)` … `@endcan` | shows the inside when the gate allows (`@cannot` for the reverse) |
| `@auth` … `@endauth`, `@guest` … `@endguest` | for signed-in users, or guests |
| `@error("title")` … `@enderror` | when the field has an error, with it in `message` |
| `@push("x")` … `@endpush`, `@stack("x")` | stacks |
| `@vite("resources/js/app.js")` | Vite's tags (see [Frontend](frontend.html)) |

`@can` and `can(...)` check the gate while the page renders, which needs the multi-threaded runtime: `App::start`
uses it, and tests should use `#[tokio::test(flavor = "multi_thread")]`.

## Control flow shorthand

Loops, conditions and layouts can be written with `@` shorthand too. `$` and `->` are understood:

```html
@extends('layouts.app')

@section('title', 'Posts')

@section('content')
  @forelse($posts as $post)
    <h2>{{ $post->title }}</h2>
    @if($post->published && !$post->pinned) <small>published</small> @endif
  @empty
    <p>No posts yet.</p>
  @endforelse

  @foreach($settings as $key => $value) {{ $key }}: {{ $value }} @endforeach
  @include('partials.footer')
  {!! $post->html !!}
@endsection
```

`@yield('title', 'Default')`, `@unless`, `@isset`, `@empty($x)`, `@json($data)`, `@lang('messages.hi')`,
`@checked($on)`, `@selected($on)` and `@disabled($on)` work the same way. `{!! !!}` prints without escaping:
only use it for HTML you trust.
