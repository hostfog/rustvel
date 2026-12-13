//! Files sent in `multipart/form-data` forms.
//!
//! ```ignore
//! let data = req.validate_with(&[("avatar", "required|image|max:2048")]).await?;   // max in kilobytes
//! let file = req.file("avatar").expect("validated");
//! let path = file.store("public", "avatars").await?;                          // "avatars/Xk3...9.png"
//! ```

use std::convert::Infallible;

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// An uploaded file, held in memory.
#[derive(Debug, Clone)]
pub struct UploadedFile {
    /// The form field's name.
    pub field: String,
    /// The name on the visitor's computer. Never use it as a path: it's whatever they sent.
    pub name: String,
    pub content_type: String,
    pub bytes: Bytes,
}

/// What validation and typed forms see of a file: `avatar: FileInfo` in a `#[derive(Validate)]` struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub extension: String,
}

impl UploadedFile {
    pub fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    /// The extension from the original name, lowercase, letters and digits only: `png`.
    pub fn extension(&self) -> String {
        self.name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .filter(|e| e.chars().all(|c| c.is_ascii_alphanumeric()) && e.len() <= 10)
            .unwrap_or_default()
    }

    pub fn is_image(&self) -> bool {
        self.content_type.starts_with("image/")
    }

    /// Saves it under `dir` on a disk with a random name, keeping the extension. Returns the path on the disk.
    /// Extensions a browser would run as a page or script are dropped, so a file served back from a public disk
    /// can't run JavaScript on the app's own site.
    pub async fn store(&self, disk: &str, dir: &str) -> std::io::Result<String> {
        const ACTIVE: &[&str] = &[
            "html", "htm", "xhtml", "xht", "shtml", "svg", "svgz", "xml", "xsl", "xslt", "js", "mjs", "php", "phtml",
            "swf",
        ];
        let ext = Some(self.extension()).filter(|e| !ACTIVE.contains(&e.as_str())).unwrap_or_default();
        let name = rustvel_crypto::random_string(40);
        let file = if ext.is_empty() { name } else { format!("{name}.{ext}") };
        let path = if dir.trim_matches('/').is_empty() { file } else { format!("{}/{file}", dir.trim_matches('/')) };
        self.store_as(disk, &path).await?;
        Ok(path)
    }

    /// Saves it at `path` on a disk.
    pub async fn store_as(&self, disk: &str, path: &str) -> std::io::Result<()> {
        rustvel_storage::disk(disk).put(path, &self.bytes).await
    }

    pub(crate) fn info(&self) -> Value {
        json!({ "_file": true, "name": self.name, "size": self.size(), "mime": self.content_type, "extension": self.extension() })
    }
}

/// Splits a multipart body into text fields and files.
pub async fn parse(body: Bytes, content_type: &str) -> (Vec<(String, String)>, Vec<UploadedFile>) {
    let Ok(boundary) = multer::parse_boundary(content_type) else { return (Vec::new(), Vec::new()) };
    let stream = futures_util::stream::once(async move { Ok::<_, Infallible>(body) });
    let mut parts = multer::Multipart::new(stream, boundary);
    let (mut fields, mut files) = (Vec::new(), Vec::new());
    while let Ok(Some(field)) = parts.next_field().await {
        let name = field.name().unwrap_or_default().to_string();
        match field.file_name().map(str::to_string) {
            Some(file_name) => {
                let content_type =
                    field.content_type().map(|m| m.to_string()).unwrap_or_else(|| "application/octet-stream".into());
                let Ok(bytes) = field.bytes().await else { break };
                if !file_name.is_empty() {
                    files.push(UploadedFile { field: name, name: file_name, content_type, bytes });
                }
            }
            None => {
                let Ok(text) = field.text().await else { break };
                fields.push((name, text));
            }
        }
    }
    (fields, files)
}
