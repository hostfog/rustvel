//! `rustvel serve --watch`: runs the app and restarts it when its code changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, SystemTime};
use std::{fs, thread};

/// Folders whose `.rs` and `.toml` files trigger a restart. Views and translations reload by themselves in debug.
const WATCHED: &[&str] = &["src", "routes", "database", "config", "Cargo.toml", ".env"];

fn snapshot(root: &Path) -> HashMap<PathBuf, SystemTime> {
    let mut out = HashMap::new();
    let mut stack: Vec<PathBuf> = WATCHED.iter().map(|w| root.join(w)).collect();
    while let Some(path) = stack.pop() {
        let Ok(meta) = fs::metadata(&path) else { continue };
        if meta.is_dir() {
            if let Ok(entries) = fs::read_dir(&path) {
                stack.extend(entries.flatten().map(|e| e.path()));
            }
        } else if path.extension().is_some_and(|e| e == "rs" || e == "toml") || path.ends_with(".env") {
            if let Ok(modified) = meta.modified() {
                out.insert(path, modified);
            }
        }
    }
    out
}

fn start(root: &Path, args: &[String]) -> std::io::Result<Child> {
    let serve_args: Vec<&String> = args.iter().filter(|a| *a != "--watch").collect();
    println!("  Building and starting...");
    Command::new("cargo").args(["run", "--quiet", "--"]).args(serve_args).current_dir(root).spawn()
}

pub(crate) fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let mut child = start(root, args).map_err(|e| format!("couldn't run cargo: {e}"))?;
    let mut last = snapshot(root);
    println!("  Watching for changes. Ctrl+C stops.");
    loop {
        thread::sleep(Duration::from_millis(500));
        let now = snapshot(root);
        if now != last {
            // Let an editor finish writing several files before restarting once.
            thread::sleep(Duration::from_millis(300));
            last = snapshot(root);
            println!("  Changed: restarting.");
            let _ = child.kill();
            let _ = child.wait();
            child = start(root, args).map_err(|e| format!("couldn't run cargo: {e}"))?;
            // Vite's dev server watches this file and reloads the browser.
            let mark = root.join("storage/framework/restarted");
            let _ = fs::create_dir_all(root.join("storage/framework"));
            let _ = fs::write(mark, format!("{:?}", std::time::SystemTime::now()));
        }
    }
}

/// `rustvel dev`: Vite (when the app has a package.json) and the server with `--watch`, together.
pub(crate) fn dev(root: &Path) -> Result<(), String> {
    let mut vite = None;
    if root.join("package.json").exists() {
        if root.join("node_modules").exists() {
            let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
            match std::process::Command::new(npm).args(["run", "dev"]).current_dir(root).spawn() {
                Ok(child) => vite = Some(child),
                Err(err) => eprintln!("  Couldn't start Vite ({err}); serving without it."),
            }
        } else {
            println!("  Run `npm install` once to get Vite and hot reloading; serving without it for now.");
        }
    }
    let result = run(root, &["serve".to_string(), "--watch".to_string()]);
    if let Some(mut child) = vite {
        let _ = child.kill();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_changes() {
        let root = std::env::temp_dir().join(format!("rustvel-watch-{}", std::process::id()));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("src/notes.txt"), "ignored").unwrap();
        let first = snapshot(&root);
        assert_eq!(first.len(), 1);
        thread::sleep(Duration::from_millis(20));
        fs::write(root.join("src/lib.rs"), "").unwrap();
        assert_ne!(snapshot(&root), first);
        let _ = fs::remove_dir_all(root);
    }
}
