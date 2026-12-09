//! Browser tests: a real Chrome clicks through your app.
//!
//! ```ignore
//! #[tokio::test(flavor = "multi_thread")]
//! async fn signing_in() {
//!     let server = TestServer::start(app()).await;
//!     let browser = Browser::launch().await.unwrap();
//!     let page = browser.visit(&server.url("/login")).await.unwrap();
//!     page.type_into("input[name=email]", "ann@example.com").await.unwrap();
//!     page.type_into("input[name=password]", "password1").await.unwrap();
//!     page.click("button[type=submit]").await.unwrap();
//!     page.wait_for_text("Dashboard").await.unwrap();
//!     page.assert_path("/dashboard").await;
//!     page.screenshot("tests/screenshots/dashboard.png").await.unwrap();
//! }
//! ```
//!
//! Chrome or Chromium must be installed; set `RUSTVEL_CHROME` to its path if it isn't found. It runs headless.
//! Add this crate under `[dev-dependencies]`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio_tungstenite::tungstenite::Message;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// How long the `wait_for` methods wait.
const WAIT: Duration = Duration::from_secs(10);

fn find_chrome() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("RUSTVEL_CHROME") {
        return Some(PathBuf::from(path));
    }
    let names = ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome"];
    let paths = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&paths) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

/// A headless Chrome. Closing it (or dropping it) ends the process.
pub struct Browser {
    child: Child,
    outgoing: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: Arc<AtomicU64>,
    profile: PathBuf,
}

impl Browser {
    pub async fn launch() -> Result<Self> {
        let chrome = find_chrome().ok_or("couldn't find Chrome or Chromium; set RUSTVEL_CHROME to its path")?;
        let profile = std::env::temp_dir().join(format!("rustvel-browser-{}-{}", std::process::id(), next_id()));
        let mut child = Command::new(chrome)
            .args([
                "--headless=new",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-gpu",
                "--disable-dev-shm-usage",
                "--window-size=1280,900",
            ])
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(if is_root() { vec!["--no-sandbox"] } else { vec![] })
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;

        // Chrome prints where its DevTools socket listens.
        let stderr = child.stderr.take().ok_or("no stderr from Chrome")?;
        let mut lines = BufReader::new(stderr).lines();
        let url = tokio::time::timeout(Duration::from_secs(20), async {
            while let Some(line) = lines.next_line().await? {
                if let Some(url) = line.split("DevTools listening on ").nth(1) {
                    return Ok::<_, Error>(url.trim().to_string());
                }
            }
            Err("Chrome exited before it was ready".into())
        })
        .await
        .map_err(|_| "Chrome didn't start in time")??;
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });

        let (socket, _) = tokio_tungstenite::connect_async(url.as_str()).await?;
        let (mut sink, mut stream) = socket.split();
        let (outgoing, mut queue) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(text) = queue.recv().await {
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        });
        let pending: Pending = Arc::default();
        let replies = pending.clone();
        tokio::spawn(async move {
            while let Some(Ok(message)) = stream.next().await {
                let Message::Text(text) = message else { continue };
                let Ok(reply) = serde_json::from_str::<Value>(&text) else { continue };
                if let Some(id) = reply["id"].as_u64() {
                    if let Some(waiting) = replies.lock().await.remove(&id) {
                        let _ = waiting.send(reply);
                    }
                }
            }
        });
        Ok(Self { child, outgoing, pending, next: Arc::new(AtomicU64::new(1)), profile })
    }

    fn connection(&self) -> Connection {
        Connection { outgoing: self.outgoing.clone(), pending: self.pending.clone(), next: self.next.clone() }
    }

    /// Opens a new tab at `url`.
    pub async fn visit(&self, url: &str) -> Result<Page> {
        let conn = self.connection();
        let target = conn.call(None, "Target.createTarget", json!({ "url": "about:blank" })).await?;
        let target_id = target["targetId"].as_str().ok_or("no target id")?.to_string();
        let attached =
            conn.call(None, "Target.attachToTarget", json!({ "targetId": target_id, "flatten": true })).await?;
        let session = attached["sessionId"].as_str().ok_or("no session id")?.to_string();
        let page = Page { conn, session };
        page.call("Page.enable", json!({})).await?;
        page.call("Runtime.enable", json!({})).await?;
        page.visit(url).await?;
        Ok(page)
    }

    pub async fn close(mut self) {
        let _ = self.child.kill().await;
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}

fn next_id() -> u64 {
    static N: AtomicU64 = AtomicU64::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

#[cfg(unix)]
fn is_root() -> bool {
    std::env::var("USER").is_ok_and(|u| u == "root") || std::env::var("HOME").is_ok_and(|h| h == "/root")
}

#[cfg(not(unix))]
fn is_root() -> bool {
    false
}

#[derive(Clone)]
struct Connection {
    outgoing: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: Arc<AtomicU64>,
}

impl Connection {
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        self.outgoing.send(message.to_string()).map_err(|_| "the browser closed")?;
        let reply =
            tokio::time::timeout(Duration::from_secs(30), rx).await.map_err(|_| format!("{method} timed out"))??;
        if let Some(error) = reply.get("error") {
            return Err(format!("{method}: {}", error["message"]).into());
        }
        Ok(reply["result"].clone())
    }
}

/// One tab.
pub struct Page {
    conn: Connection,
    session: String,
}

/// JavaScript string literal for `text`.
fn js(text: &str) -> String {
    Value::String(text.to_string()).to_string()
}

impl Page {
    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.conn.call(Some(&self.session), method, params).await
    }

    /// Runs JavaScript in the page and returns its value (promises are awaited).
    pub async fn script(&self, code: &str) -> Result<Value> {
        let reply = self
            .call("Runtime.evaluate", json!({ "expression": code, "awaitPromise": true, "returnByValue": true }))
            .await?;
        if let Some(exception) = reply.get("exceptionDetails") {
            return Err(format!(
                "script failed: {}",
                exception["exception"]["description"].as_str().unwrap_or("error")
            )
            .into());
        }
        Ok(reply["result"]["value"].clone())
    }

    /// Goes to `url` and waits for the page to load.
    pub async fn visit(&self, url: &str) -> Result<&Self> {
        self.call("Page.navigate", json!({ "url": url })).await?;
        self.wait_for_load().await?;
        Ok(self)
    }

    async fn wait_for_load(&self) -> Result<()> {
        // A moment for a navigation to start, then until the document is complete.
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.wait_until("document.readyState === 'complete'", "the page to load").await
    }

    /// Polls a JavaScript condition until it's true.
    pub async fn wait_until(&self, condition: &str, what: &str) -> Result<()> {
        let started = std::time::Instant::now();
        loop {
            if self.script(&format!("!!({condition})")).await.ok() == Some(Value::Bool(true)) {
                return Ok(());
            }
            if started.elapsed() > WAIT {
                return Err(format!("waited {}s for {what}", WAIT.as_secs()).into());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn wait_for(&self, selector: &str) -> Result<&Self> {
        self.wait_until(&format!("document.querySelector({})", js(selector)), selector).await?;
        Ok(self)
    }

    pub async fn wait_for_text(&self, text: &str) -> Result<&Self> {
        self.wait_until(
            &format!("document.body && document.body.innerText.includes({})", js(text)),
            &format!("`{text}`"),
        )
        .await?;
        Ok(self)
    }

    pub async fn wait_until_missing(&self, selector: &str) -> Result<&Self> {
        self.wait_until(&format!("!document.querySelector({})", js(selector)), &format!("{selector} to go")).await?;
        Ok(self)
    }

    /// Clicks the first element matching `selector`, then waits for any page it opens to load.
    pub async fn click(&self, selector: &str) -> Result<&Self> {
        self.wait_for(selector).await?;
        self.script(&format!("document.querySelector({}).click()", js(selector))).await?;
        self.wait_for_load().await?;
        Ok(self)
    }

    /// Clicks the link or button whose text is `text`.
    pub async fn click_link(&self, text: &str) -> Result<&Self> {
        let found = format!(
            "[...document.querySelectorAll('a, button, [role=button], input[type=submit]')].find(e => (e.innerText || e.value || '').trim() === {})",
            js(text)
        );
        self.wait_until(&found, &format!("a link or button `{text}`")).await?;
        self.script(&format!("({found}).click()")).await?;
        self.wait_for_load().await?;
        Ok(self)
    }

    /// Types into an input (replacing what's there), the way a person would: `input` and `change` events fire.
    pub async fn type_into(&self, selector: &str, text: &str) -> Result<&Self> {
        self.wait_for(selector).await?;
        self.script(&format!(
            "(() => {{ const e = document.querySelector({s}); e.focus();
              const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(e), 'value').set; set.call(e, {t});
              e.dispatchEvent(new Event('input', {{ bubbles: true }})); e.dispatchEvent(new Event('change', {{ bubbles: true }})); }})()",
            s = js(selector),
            t = js(text)
        ))
        .await?;
        Ok(self)
    }

    /// Ticks or unticks a checkbox.
    pub async fn check(&self, selector: &str, on: bool) -> Result<&Self> {
        self.wait_for(selector).await?;
        self.script(&format!(
            "(() => {{ const e = document.querySelector({}); if (e.checked !== {on}) e.click(); }})()",
            js(selector)
        ))
        .await?;
        Ok(self)
    }

    /// Picks an option of a `<select>` by its value.
    pub async fn select(&self, selector: &str, value: &str) -> Result<&Self> {
        self.wait_for(selector).await?;
        self.script(&format!(
            "(() => {{ const e = document.querySelector({}); e.value = {}; e.dispatchEvent(new Event('change', {{ bubbles: true }})); }})()",
            js(selector),
            js(value)
        ))
        .await?;
        Ok(self)
    }

    /// Submits the form that holds `selector` (or the form itself), as pressing Enter would.
    pub async fn submit(&self, selector: &str) -> Result<&Self> {
        self.wait_for(selector).await?;
        self.script(&format!(
            "(() => {{ const e = document.querySelector({}); const f = e.form || e.closest('form') || e; f.requestSubmit ? f.requestSubmit() : f.submit(); }})()",
            js(selector)
        ))
        .await?;
        self.wait_for_load().await?;
        Ok(self)
    }

    pub async fn text(&self, selector: &str) -> Result<String> {
        self.wait_for(selector).await?;
        Ok(self
            .script(&format!("document.querySelector({}).innerText", js(selector)))
            .await?
            .as_str()
            .unwrap_or("")
            .to_string())
    }

    pub async fn value(&self, selector: &str) -> Result<String> {
        self.wait_for(selector).await?;
        Ok(self
            .script(&format!("document.querySelector({}).value", js(selector)))
            .await?
            .as_str()
            .unwrap_or("")
            .to_string())
    }

    pub async fn path(&self) -> Result<String> {
        Ok(self.script("location.pathname").await?.as_str().unwrap_or("").to_string())
    }

    pub async fn title(&self) -> Result<String> {
        Ok(self.script("document.title").await?.as_str().unwrap_or("").to_string())
    }

    #[track_caller]
    pub fn assert_see(&self, text: &str) -> impl std::future::Future<Output = ()> + '_ {
        let caller = std::panic::Location::caller();
        let text = text.to_string();
        async move {
            if let Err(err) = self.wait_for_text(&text).await {
                let body = self.script("document.body.innerText").await.unwrap_or_default();
                panic!("{err} ({caller}); the page says: {}", body.as_str().unwrap_or(""));
            }
        }
    }

    #[track_caller]
    pub fn assert_dont_see(&self, text: &str) -> impl std::future::Future<Output = ()> + '_ {
        let caller = std::panic::Location::caller();
        let text = text.to_string();
        async move {
            let body = self.script("document.body.innerText").await.unwrap_or_default();
            assert!(!body.as_str().unwrap_or("").contains(&text), "`{text}` is on the page ({caller})");
        }
    }

    #[track_caller]
    pub fn assert_path(&self, expected: &str) -> impl std::future::Future<Output = ()> + '_ {
        let caller = std::panic::Location::caller();
        let expected = expected.to_string();
        async move {
            let condition = format!("location.pathname === {}", js(&expected));
            if self.wait_until(&condition, &expected).await.is_err() {
                panic!("expected to be on {expected}, but on {} ({caller})", self.path().await.unwrap_or_default());
            }
        }
    }

    /// Saves a PNG of what's on screen.
    pub async fn screenshot(&self, path: impl AsRef<Path>) -> Result<()> {
        use base64::Engine;
        let shot = self.call("Page.captureScreenshot", json!({ "format": "png" })).await?;
        let png = base64::engine::general_purpose::STANDARD.decode(shot["data"].as_str().unwrap_or(""))?;
        if let Some(dir) = path.as_ref().parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, png)?;
        Ok(())
    }

    /// Resizes the window, to test small screens: `resize(390, 844)`.
    pub async fn resize(&self, width: u32, height: u32) -> Result<&Self> {
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": width < 600 }),
        )
        .await?;
        Ok(self)
    }
}
