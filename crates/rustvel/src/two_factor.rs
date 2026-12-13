//! Two-factor login with an authenticator app, plus recovery codes.
//!
//! The users table needs `two_factor_secret`, `two_factor_recovery_codes` and `two_factor_confirmed_at` (all
//! nullable text and datetime; new apps have them).
//!
//! ```ignore
//! // settings page: start, show the QR code from `uri`, then confirm with a code from the app
//! let setup = two_factor::enable(user.id).await?;
//! let recovery = two_factor::confirm(user.id, &code).await?;      // Some(codes) shown once, or None if the code was wrong
//!
//! // login: after the password checks out
//! if two_factor::enabled(user.id).await? {
//!     two_factor::begin(user.id, remember);                       // then send them to the challenge page
//! }
//!
//! // the challenge page
//! match two_factor::attempt(&code).await? {
//!     Some(user_id) => { auth::login_id(user_id); /* redirect_intended */ }
//!     None => { /* wrong code */ }
//! }
//! ```

use rustvel_db::table;
use rustvel_http::session;
use serde_json::{json, Value};

const PENDING: &str = "_two_factor_user";
const REMEMBER: &str = "_two_factor_remember";

fn users() -> String {
    rustvel_core::config::get_or("auth.table", "users".to_string())
}

async fn row(user_id: i64) -> rustvel_db::Result<Option<rustvel_db::Row>> {
    table(&users()).where_("id", user_id).first().await
}

fn text(row: &rustvel_db::Row, column: &str) -> Option<String> {
    row.get(column).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

/// What the user needs to set up the app: the secret to type in, and the link for the QR code.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Setup {
    pub secret: String,
    pub uri: String,
}

/// Whether two-factor login is on for the user (set up and confirmed).
pub async fn enabled(user_id: i64) -> rustvel_db::Result<bool> {
    Ok(row(user_id)
        .await?
        .is_some_and(|r| text(&r, "two_factor_secret").is_some() && text(&r, "two_factor_confirmed_at").is_some()))
}

/// Starts setup with a fresh secret. Two-factor stays off until [`confirm`] gets a good code.
pub async fn enable(user_id: i64) -> rustvel_db::Result<Setup> {
    let secret = rustvel_crypto::totp::secret();
    table(&users())
        .where_("id", user_id)
        .update(json!({
            "two_factor_secret": rustvel_crypto::encrypt_string(&secret),
            "two_factor_recovery_codes": Value::Null,
            "two_factor_confirmed_at": Value::Null,
        }))
        .await?;
    let account = row(user_id).await?.and_then(|r| text(&r, "email")).unwrap_or_else(|| user_id.to_string());
    let issuer: String = rustvel_core::config::get_or("app.name", "Rustvel".to_string());
    Ok(Setup { uri: rustvel_crypto::totp::uri(&issuer, &account, &secret), secret })
}

/// Setup that was started but not confirmed, so the page can show the QR code again after a reload.
pub async fn pending_setup(user_id: i64) -> rustvel_db::Result<Option<Setup>> {
    let Some(row) = row(user_id).await? else { return Ok(None) };
    if text(&row, "two_factor_confirmed_at").is_some() {
        return Ok(None);
    }
    let Some(secret) = text(&row, "two_factor_secret").and_then(|s| rustvel_crypto::decrypt_string(&s)) else {
        return Ok(None);
    };
    let account = text(&row, "email").unwrap_or_else(|| user_id.to_string());
    let issuer: String = rustvel_core::config::get_or("app.name", "Rustvel".to_string());
    Ok(Some(Setup { uri: rustvel_crypto::totp::uri(&issuer, &account, &secret), secret }))
}

async fn secret_of(user_id: i64) -> rustvel_db::Result<Option<String>> {
    Ok(row(user_id).await?.and_then(|r| text(&r, "two_factor_secret")).and_then(|s| rustvel_crypto::decrypt_string(&s)))
}

fn new_codes() -> Vec<String> {
    (0..8)
        .map(|_| {
            format!(
                "{}-{}",
                rustvel_crypto::random_string(5).to_lowercase(),
                rustvel_crypto::random_string(5).to_lowercase()
            )
        })
        .collect()
}

async fn store_codes(user_id: i64, codes: &[String]) -> rustvel_db::Result<()> {
    let hashed: Vec<String> = codes.iter().map(|c| rustvel_crypto::sha256_hex(c)).collect();
    table(&users())
        .where_("id", user_id)
        .update(json!({ "two_factor_recovery_codes": json!(hashed).to_string() }))
        .await?;
    Ok(())
}

/// Finishes setup: with a right code, turns two-factor on and returns the recovery codes (shown once).
pub async fn confirm(user_id: i64, code: &str) -> rustvel_db::Result<Option<Vec<String>>> {
    let Some(secret) = secret_of(user_id).await? else { return Ok(None) };
    if !rustvel_crypto::totp::verify(&secret, code) {
        return Ok(None);
    }
    let codes = new_codes();
    store_codes(user_id, &codes).await?;
    table(&users())
        .where_("id", user_id)
        .update(json!({ "two_factor_confirmed_at": rustvel_core::time::now() }))
        .await?;
    Ok(Some(codes))
}

/// Makes a new set of recovery codes; the old ones stop working.
pub async fn regenerate_recovery_codes(user_id: i64) -> rustvel_db::Result<Vec<String>> {
    let codes = new_codes();
    store_codes(user_id, &codes).await?;
    Ok(codes)
}

/// How many recovery codes are left.
pub async fn recovery_codes_left(user_id: i64) -> rustvel_db::Result<usize> {
    let stored = row(user_id).await?.and_then(|r| text(&r, "two_factor_recovery_codes")).unwrap_or_default();
    Ok(serde_json::from_str::<Vec<String>>(&stored).map(|c| c.len()).unwrap_or(0))
}

pub async fn disable(user_id: i64) -> rustvel_db::Result<()> {
    table(&users())
        .where_("id", user_id)
        .update(json!({ "two_factor_secret": Value::Null, "two_factor_recovery_codes": Value::Null, "two_factor_confirmed_at": Value::Null }))
        .await?;
    Ok(())
}

/// After the password is right but before they're signed in: remembers who is on the challenge page.
pub fn begin(user_id: i64, remember: bool) {
    session::session().put(PENDING, user_id);
    session::session().put(REMEMBER, remember);
}

/// Who is waiting on the challenge page, if anyone.
pub fn pending() -> Option<i64> {
    session::session().get::<i64>(PENDING)
}

/// Whether they asked to be remembered when they logged in.
pub fn pending_remember() -> bool {
    session::session().get::<bool>(REMEMBER).unwrap_or(false)
}

/// Checks a code from the app, or a recovery code (which then stops working). On success returns the user id and
/// clears the pending state; the caller signs them in.
pub async fn attempt(code: &str) -> rustvel_db::Result<Option<i64>> {
    let Some(user_id) = pending() else { return Ok(None) };
    let code = code.trim();
    let mut ok = match secret_of(user_id).await? {
        // A code works once: the same six digits can't be replayed inside their time window. The TOTP check ignores
        // anything that isn't a digit, so the "used" key must too, or `123 456` would replay `123456`.
        Some(secret) => {
            let digits: String = code.chars().filter(char::is_ascii_digit).collect();
            rustvel_crypto::totp::verify(&secret, &digits)
                && rustvel_cache::add(&format!("two-factor-used:{user_id}:{digits}"), true, 120).await
        }
        None => false,
    };
    if !ok {
        let stored = row(user_id).await?.and_then(|r| text(&r, "two_factor_recovery_codes")).unwrap_or_default();
        let mut codes: Vec<String> = serde_json::from_str(&stored).unwrap_or_default();
        let given = rustvel_crypto::sha256_hex(&code.to_lowercase());
        if let Some(at) = codes.iter().position(|c| rustvel_crypto::equals(c, &given)) {
            codes.remove(at);
            // Only if nobody else used a code meanwhile, so two requests can't both spend the same one.
            let changed = table(&users())
                .where_("id", user_id)
                .where_("two_factor_recovery_codes", stored.as_str())
                .update(json!({ "two_factor_recovery_codes": json!(codes).to_string() }))
                .await?;
            ok = changed == 1;
        }
    }
    if ok {
        session::session().pull::<i64>(PENDING);
        session::session().pull::<bool>(REMEMBER);
        return Ok(Some(user_id));
    }
    Ok(None)
}
