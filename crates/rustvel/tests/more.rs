//! Feature flags, casts and appended values, and shorthand loops in a real page.

use rustvel::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
#[model(hidden = "phone, secret", appends = "full_name")]
struct User {
    id: i64,
    first_name: String,
    last_name: String,
    #[serde(with = "casts::encrypted")]
    phone: String,
    #[serde(with = "casts::encrypted_option", default)]
    secret: Option<String>,
    #[serde(with = "casts::comma_list", default)]
    tags: Vec<String>,
    settings: Settings,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Settings {
    theme: String,
    beta: bool,
}

impl User {
    fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }
}

struct Tables;

impl Migration for Tables {
    fn name(&self) -> &'static str {
        "0001_users"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("first_name", 100);
            t.string("last_name", 100);
            t.text("phone");
            t.text("secret").nullable();
            t.string("tags", 255).nullable();
            t.text("settings");
        });
    }
    fn down(&self, _: &mut Schema) {}
}

async fn page() -> Result {
    let empty: Vec<i64> = Vec::new();
    let users = User::all().await?;
    view("people", context! { users, empty, title => "People" })
}

fn web() {
    route::get("/people", page);
    route::get("/beta", || async { "beta" }).middleware(feature::ensure("beta"));
}

#[tokio::test(flavor = "multi_thread")]
async fn features_casts_and_shorthand() {
    let base = std::env::temp_dir().join(format!("rustvel-more-{}", std::process::id()));
    std::fs::create_dir_all(base.join("views/layouts")).unwrap();
    std::fs::write(
        base.join("views/layouts/main.html"),
        "<title>@yield('title', 'App')</title><main>@yield('content')</main>",
    )
    .unwrap();
    std::fs::write(
        base.join("views/people.html"),
        r#"@extends('layouts.main')
@section('title', $title)
@section('content')
@foreach($users as $user)<p>{{ $user->first_name }}@if($user->settings->beta && !$user->tags|length == 0) beta @endif</p>@endforeach
@forelse($empty as $x) {{ $x }} @empty <i>none</i> @endforelse
@feature("beta")<b>beta on</b>@endfeature
@endsection"#,
    )
    .unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Tables), Box::new(feature::FeaturesTable)]).await.unwrap();

    // casts and appended values
    let ann = User::create(json!({
        "first_name": "Ann", "last_name": "Lee", "phone": rustvel::crypto::encrypt_string("+447700900123"),
        "tags": "rust,web", "settings": { "theme": "dark", "beta": true }
    }))
    .await
    .unwrap();
    assert_eq!(ann.phone, "+447700900123");
    assert_eq!(ann.tags, ["rust", "web"]);
    assert_eq!(ann.settings, Settings { theme: "dark".into(), beta: true });
    let stored: String = DB::table("users").value("phone").await.unwrap().unwrap().as_str().unwrap().into();
    assert_ne!(stored, "+447700900123", "kept encrypted");
    let mut ann = User::find(1).await.unwrap().unwrap();
    ann.secret = Some("totp-seed".into());
    ann.save().await.unwrap();
    assert_eq!(User::find(1).await.unwrap().unwrap().secret.as_deref(), Some("totp-seed"));
    let public = ann.public();
    assert_eq!(public["full_name"], "Ann Lee");
    assert!(public.get("phone").is_none() && public.get("secret").is_none());

    // feature flags
    feature::define("beta", |user| async move { user == Some(1) });
    feature::define_value("button", |_| async { json!("orange") });
    assert!(!feature::active("beta").await.unwrap(), "guests aren't in");
    assert!(feature::for_user(1).active("beta").await.unwrap());
    assert_eq!(feature::value("button").await.unwrap(), "orange");
    assert!(!feature::active("undefined").await.unwrap());
    feature::for_user(2).activate("beta").await.unwrap();
    assert!(feature::for_user(2).active("beta").await.unwrap());
    feature::for_scope("team:5").activate_with("plan", json!("pro")).await.unwrap();
    assert_eq!(feature::for_scope("team:5").value("plan").await.unwrap(), "pro");
    assert_eq!(DB::table("features").where_("name", "beta").count().await.unwrap(), 3, "answers are stored");

    let mut guest = TestClient::new(App::bare().web(web));
    guest.get("/beta").await.assert_not_found();
    guest
        .get("/people")
        .await
        .assert_ok()
        .assert_see("<title>People</title>")
        .assert_see("<p>Ann beta </p>")
        .assert_see("<i>none</i>")
        .assert_dont_see("beta on");
    let mut member = TestClient::new(App::bare().web(web)).acting_as(&ann);
    member.get("/beta").await.assert_ok();
    member.get("/people").await.assert_see("beta on");

    feature::deactivate_for_everyone("beta").await.unwrap();
    member.get("/beta").await.assert_not_found();
    feature::purge("beta").await.unwrap();
    member.get("/beta").await.assert_ok();

    let _ = std::fs::remove_dir_all(base);
}
