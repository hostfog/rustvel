//! Embeds every file under `templates/starter` (and the kits' overlays: `react`, `vue`, `live`, `spa`, `api`) so `rustvel new` needs
//! nothing on disk.

use std::path::Path;
use std::{env, fs};

fn walk(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<_> = fs::read_dir(dir).expect("templates folder").flatten().collect();
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, root, out);
        } else {
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            out.push(format!("({rel:?}, include_str!({:?})),", path.display().to_string()));
        }
    }
}

fn main() {
    let mut code = String::new();
    for (name, dir) in
        [("STARTER", "starter"), ("REACT", "react"), ("VUE", "vue"), ("LIVE", "live"), ("SPA", "spa"), ("API", "api")]
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates").join(dir);
        println!("cargo:rerun-if-changed={}", root.display());
        let mut files = Vec::new();
        walk(&root, &root, &mut files);
        code.push_str(&format!("pub const {name}: &[(&str, &str)] = &[\n{}\n];\n", files.join("\n")));
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("starter.rs"), code).unwrap();
}
