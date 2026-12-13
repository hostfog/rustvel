//! Sign in with Google, GitHub, Facebook, X, LinkedIn, Microsoft, GitLab, Bitbucket, Slack or any OAuth 2
//! provider.
//!
//! `config/services.toml`:
//!
//! ```toml
//! [github]
//! client_id = "${GITHUB_CLIENT_ID:}"
//! client_secret = "${GITHUB_CLIENT_SECRET:}"
//! redirect = "${APP_URL:http://127.0.0.1:8000}/auth/github/callback"
//!
//! [google]
//! client_id = "${GOOGLE_CLIENT_ID:}"
//! client_secret = "${GOOGLE_CLIENT_SECRET:}"
//! redirect = "${APP_URL:http://127.0.0.1:8000}/auth/google/callback"
//! ```
//!
//! ```ignore
//! route::get("/auth/{provider}/redirect", |req: Request| async move {
//!     social::driver(req.param("provider").unwrap_or(""))?.redirect()
//! });
//!
//! route::get("/auth/{provider}/callback", |req: Request| async move {
//!     let social = social::driver(req.param("provider").unwrap_or(""))?.user(&req).await?;
//!     // Prefer the provider's id (`social.id`) to find a returning user. `email` is only filled in when the provider
//!     // says it checked the address, but Microsoft's work and school accounts let users edit theirs: don't use it
//!     // alone to sign in to an existing account from there.
//!     let user = User::first_where("email", &social.email).await?;   // or create one
//!     auth::login(&user);
//!     redirect("/dashboard")
//! });
//! ```
//!
//! Any other provider works with its URLs in the config: `authorize_url`, `token_url` and `user_url`, and the
//! profile fields read with `id_field`, `name_field`, `email_field` and `avatar_field`.

use std::sync::OnceLock;

use rustvel_http::{session, Error, Request};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;

const STATE_KEY: &str = "_social_state";
const VERIFIER_KEY: &str = "_social_verifier";

/// The person who signed in at the provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocialUser {
    /// Their id at the provider, as text.
    pub id: String,
    pub name: Option<String>,
    pub nickname: Option<String>,
    pub email: Option<String>,
    pub avatar: Option<String>,
    pub token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i64>,
    /// The provider's whole profile, for anything not above.
    pub raw: Value,
}

/// A provider's endpoints and settings.
#[derive(Debug, Clone)]
pub struct Provider {
    name: String,
    authorize_url: String,
    token_url: String,
    user_url: String,
    emails_url: Option<String>,
    scopes: Vec<String>,
    fields: [String; 5],
    stateless: bool,
    pkce: bool,
    basic_auth: bool,
    extra: Vec<(String, String)>,
}

fn setting(provider: &str, key: &str) -> Option<String> {
    rustvel_core::config::get::<String>(&format!("services.{provider}.{key}")).filter(|v| !v.is_empty())
}

/// The provider named in `services.<name>`. Unknown or unconfigured providers are a 404, so a route like
/// `/auth/{provider}/redirect` can't be pointed anywhere else.
pub fn driver(name: &str) -> Result<Provider, Error> {
    if setting(name, "client_id").is_none() {
        tracing::warn!("social: no `services.{name}.client_id` in the config");
        return Err(Error::status(404));
    }
    // (authorize, token, user, emails, scopes, [id, name, nickname, email, avatar] fields)
    let (authorize, token, user, emails, scopes, fields): (&str, &str, &str, Option<&str>, &[&str], [&str; 5]) =
        match name {
            "facebook" => (
                "https://www.facebook.com/v21.0/dialog/oauth",
                "https://graph.facebook.com/v21.0/oauth/access_token",
                "https://graph.facebook.com/v21.0/me?fields=id,name,email,picture.type(large)",
                None,
                &["email"],
                ["id", "name", "name", "email", "picture"],
            ),
            "x" | "twitter" => (
                "https://x.com/i/oauth2/authorize",
                "https://api.x.com/2/oauth2/token",
                "https://api.x.com/2/users/me?user.fields=profile_image_url",
                None,
                &["users.read", "tweet.read", "offline.access"],
                ["data.id", "data.name", "data.username", "data.email", "data.profile_image_url"],
            ),
            "linkedin" => (
                "https://www.linkedin.com/oauth/v2/authorization",
                "https://www.linkedin.com/oauth/v2/accessToken",
                "https://api.linkedin.com/v2/userinfo",
                None,
                &["openid", "profile", "email"],
                ["sub", "name", "given_name", "email", "picture"],
            ),
            "microsoft" => (
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
                "https://login.microsoftonline.com/common/oauth2/v2.0/token",
                "https://graph.microsoft.com/oidc/userinfo",
                None,
                &["openid", "profile", "email", "User.Read"],
                ["sub", "name", "given_name", "email", "picture"],
            ),
            "gitlab" => (
                "https://gitlab.com/oauth/authorize",
                "https://gitlab.com/oauth/token",
                "https://gitlab.com/api/v4/user",
                None,
                &["read_user"],
                ["id", "name", "username", "email", "avatar_url"],
            ),
            "bitbucket" => (
                "https://bitbucket.org/site/oauth2/authorize",
                "https://bitbucket.org/site/oauth2/access_token",
                "https://api.bitbucket.org/2.0/user",
                Some("https://api.bitbucket.org/2.0/user/emails"),
                &["account", "email"],
                ["uuid", "display_name", "username", "email", "links.avatar.href"],
            ),
            "slack" => (
                "https://slack.com/openid/connect/authorize",
                "https://slack.com/api/openid.connect.token",
                "https://slack.com/api/openid.connect.userInfo",
                None,
                &["openid", "profile", "email"],
                ["sub", "name", "given_name", "email", "picture"],
            ),
            "github" => (
                "https://github.com/login/oauth/authorize",
                "https://github.com/login/oauth/access_token",
                "https://api.github.com/user",
                Some("https://api.github.com/user/emails"),
                &["read:user", "user:email"],
                ["id", "name", "login", "email", "avatar_url"],
            ),
            "google" => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                "https://openidconnect.googleapis.com/v1/userinfo",
                None,
                &["openid", "profile", "email"],
                ["sub", "name", "given_name", "email", "picture"],
            ),
            _ => ("", "", "", None, &[], ["id", "name", "nickname", "email", "avatar"]),
        };
    let pick = |key: &str, default: &str| setting(name, key).unwrap_or_else(|| default.to_string());
    let provider = Provider {
        name: name.to_string(),
        authorize_url: pick("authorize_url", authorize),
        token_url: pick("token_url", token),
        user_url: pick("user_url", user),
        emails_url: setting(name, "emails_url").or(emails.map(str::to_string)),
        scopes: setting(name, "scopes")
            .map(|s| s.split([' ', ',']).filter(|s| !s.is_empty()).map(str::to_string).collect())
            .unwrap_or_else(|| scopes.iter().map(|s| s.to_string()).collect()),
        fields: [
            pick("id_field", fields[0]),
            pick("name_field", fields[1]),
            pick("nickname_field", fields[2]),
            pick("email_field", fields[3]),
            pick("avatar_field", fields[4]),
        ],
        stateless: false,
        // X requires PKCE; it's safe everywhere, so `pkce = true` in the config turns it on for others.
        pkce: matches!(name, "x" | "twitter") || setting(name, "pkce").is_some_and(|v| v == "true"),
        basic_auth: matches!(name, "x" | "twitter" | "bitbucket"),
        extra: Vec::new(),
    };
    if provider.authorize_url.is_empty() || provider.token_url.is_empty() || provider.user_url.is_empty() {
        tracing::warn!("social: `services.{name}` needs authorize_url, token_url and user_url");
        return Err(Error::status(404));
    }
    Ok(provider)
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().user_agent("Rustvel").build().unwrap_or_default())
}

fn encode(text: &str) -> String {
    rustvel_storage::aws_encode(text, false)
}

fn failed(message: impl std::fmt::Display) -> Error {
    tracing::warn!("social: {message}");
    Error::new(502, "Signing in with that service failed. Please try again.")
}

impl Provider {
    /// Replaces the default scopes.
    pub fn scopes(mut self, scopes: &[&str]) -> Self {
        self.scopes = scopes.iter().map(|s| s.to_string()).collect();
        self
    }

    /// Adds query parameters to the sign-in URL: `.with(&[("prompt", "select_account")])`.
    pub fn with(mut self, params: &[(&str, &str)]) -> Self {
        self.extra.extend(params.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        self
    }

    /// Sends a PKCE challenge with the sign-in, and the verifier with the code.
    pub fn with_pkce(mut self) -> Self {
        self.pkce = true;
        self
    }

    /// Skips the session `state` check, for APIs without sessions.
    pub fn stateless(mut self) -> Self {
        self.stateless = true;
        self
    }

    /// The provider's sign-in page URL. Stores the `state` value in the session unless stateless.
    pub fn redirect_url(&self) -> String {
        let mut params = vec![
            ("client_id".to_string(), setting(&self.name, "client_id").unwrap_or_default()),
            ("redirect_uri".to_string(), setting(&self.name, "redirect").unwrap_or_default()),
            ("response_type".to_string(), "code".to_string()),
            ("scope".to_string(), self.scopes.join(" ")),
        ];
        if !self.stateless {
            let state = rustvel_crypto::random_string(40);
            session::session().put(STATE_KEY, &state);
            params.push(("state".to_string(), state));
        }
        if self.pkce {
            use base64::Engine;
            let verifier = rustvel_crypto::random_string(64);
            let digest = sha2::Sha256::digest(verifier.as_bytes());
            let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
            session::session().put(VERIFIER_KEY, &verifier);
            params.push(("code_challenge".to_string(), challenge));
            params.push(("code_challenge_method".to_string(), "S256".to_string()));
        }
        params.extend(self.extra.iter().cloned());
        let query: Vec<String> = params.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect();
        let join = if self.authorize_url.contains('?') { '&' } else { '?' };
        format!("{}{join}{}", self.authorize_url, query.join("&"))
    }

    /// Sends the browser to the provider's sign-in page.
    pub fn redirect(&self) -> rustvel_http::Result {
        rustvel_http::response::redirect(self.redirect_url())
    }

    /// On the callback route: checks `state`, trades the code for a token and fetches the profile.
    pub async fn user(&self, req: &Request) -> Result<SocialUser, Error> {
        if let Some(problem) = req.query("error") {
            return Err(Error::new(403, format!("Sign in was cancelled ({problem}).")));
        }
        if !self.stateless {
            let expected: Option<String> = session::session().pull(STATE_KEY);
            let given = req.query("state").unwrap_or_default();
            if expected.is_none_or(|e| !rustvel_crypto::equals(&e, &given)) {
                return Err(Error::new(403, "The sign-in link expired. Please try again."));
            }
        }
        let code = req.query("code").ok_or_else(|| Error::new(400, "No code came back from the provider."))?;
        let token = self.token(&code).await?;
        let access = token["access_token"].as_str().ok_or_else(|| failed(format!("no access_token: {token}")))?;
        let mut user = self.user_from_token(access).await?;
        user.refresh_token = token["refresh_token"].as_str().map(str::to_string);
        user.expires_in = token["expires_in"].as_i64();
        Ok(user)
    }

    async fn token(&self, code: &str) -> Result<Value, Error> {
        let (id, secret) = (
            setting(&self.name, "client_id").unwrap_or_default(),
            setting(&self.name, "client_secret").unwrap_or_default(),
        );
        let mut form = vec![
            ("client_id", id.clone()),
            ("code", code.to_string()),
            ("redirect_uri", setting(&self.name, "redirect").unwrap_or_default()),
            ("grant_type", "authorization_code".to_string()),
        ];
        if !self.basic_auth {
            form.push(("client_secret", secret.clone()));
        }
        if self.pkce {
            let verifier: Option<String> = session::session().pull(VERIFIER_KEY);
            form.push(("code_verifier", verifier.unwrap_or_default()));
        }
        let body: Vec<String> = form.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect();
        let mut request = client()
            .post(&self.token_url)
            .header("accept", "application/json")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body.join("&"));
        if self.basic_auth {
            request = request.basic_auth(id, Some(secret));
        }
        let res = request.send().await.map_err(failed)?;
        let status = res.status();
        let text = res.text().await.map_err(failed)?;
        if !status.is_success() {
            return Err(failed(format!("token request answered {status}: {text}")));
        }
        serde_json::from_str(&text).map_err(|e| failed(format!("token reply: {e}")))
    }

    async fn get(&self, url: &str, token: &str) -> Result<Value, Error> {
        let res = client()
            .get(url)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .send()
            .await
            .map_err(failed)?;
        let status = res.status();
        if !status.is_success() {
            return Err(failed(format!("{url} answered {status}")));
        }
        res.json().await.map_err(failed)
    }

    /// The profile for a token you already have (from a mobile app, say).
    pub async fn user_from_token(&self, token: &str) -> Result<SocialUser, Error> {
        let raw = self.get(&self.user_url, token).await?;
        // Fields can be paths: `data.id`, `links.avatar.href`. Facebook's picture is `picture.data.url`.
        let text = |field: &str| {
            let mut value = &raw;
            for part in field.split('.') {
                value = &value[part];
            }
            if let Some(url) = value["data"]["url"].as_str() {
                return Some(url.to_string());
            }
            match value {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            }
        };
        // An address the provider says it hasn't checked could be anyone's: matching it to an account would hand
        // that account over. OpenID providers (Google, LinkedIn...) say so with `email_verified`.
        let unverified = matches!(&raw["email_verified"], Value::Bool(false))
            || raw["email_verified"].as_str().is_some_and(|v| v.eq_ignore_ascii_case("false"));
        let mut email = text(&self.fields[3]).filter(|_| !unverified);
        if email.is_none() && !unverified {
            if let Some(url) = &self.emails_url {
                // GitHub hides private emails from the profile; the primary verified one is in this list.
                let list = self.get(url, token).await.unwrap_or_default();
                // GitHub answers a list; Bitbucket a page with `values` and `is_primary`/`is_confirmed`.
                let all = list.as_array().or_else(|| list["values"].as_array()).cloned().unwrap_or_default();
                email = all
                    .iter()
                    .find(|e| {
                        (e["primary"] == true || e["is_primary"] == true)
                            && (e["verified"] == true || e["is_confirmed"] == true)
                    })
                    .and_then(|e| e["email"].as_str().map(str::to_string));
            }
        }
        Ok(SocialUser {
            id: text(&self.fields[0]).unwrap_or_default(),
            name: text(&self.fields[1]),
            nickname: text(&self.fields[2]),
            email,
            avatar: text(&self.fields[4]),
            token: token.to_string(),
            refresh_token: None,
            expires_in: None,
            raw,
        })
    }
}
