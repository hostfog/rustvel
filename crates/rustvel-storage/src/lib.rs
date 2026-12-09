//! Files on disks: local folders and S3-compatible buckets (AWS S3, Cloudflare R2, MinIO, DigitalOcean Spaces...).
//!
//! `config/filesystems.toml`:
//!
//! ```toml
//! default = "local"
//!
//! [disks.s3]
//! driver = "s3"
//! key = "${AWS_ACCESS_KEY_ID:}"
//! secret = "${AWS_SECRET_ACCESS_KEY:}"
//! region = "${AWS_DEFAULT_REGION:us-east-1}"
//! bucket = "${AWS_BUCKET:}"
//! endpoint = "${AWS_ENDPOINT:}"     # leave empty for AWS; set for R2, MinIO and the like
//! url = "${AWS_URL:}"               # public base URL, if the bucket is public
//! path_style = false                # true for MinIO
//! ```
//!
//! `local` (`storage/app`) and `public` (`storage/app/public`, served at `/storage`) always exist.
//!
//! ```ignore
//! storage::disk("s3").put("avatars/1.png", &bytes).await?;
//! let link = storage::disk("s3").temporary_url("avatars/1.png", 300)?;
//! ```

mod s3;

use std::io;
use std::path::{Component, Path, PathBuf};

pub use s3::{amz_date, encode as aws_encode, sha256, sign_v4, S3};

pub enum Disk {
    Local { root: PathBuf, url: Option<String> },
    S3(S3),
}

/// A disk by name: `local`, `public`, or one from `filesystems.disks`.
pub fn disk(name: &str) -> Disk {
    let base = rustvel_core::base_path().join("storage/app");
    let get = |key: &str| rustvel_core::config::get_or(&format!("filesystems.disks.{name}.{key}"), String::new());
    match (name, get("driver").as_str()) {
        (_, "s3") => Disk::S3(S3 {
            key: get("key"),
            secret: get("secret"),
            region: Some(get("region")).filter(|r| !r.is_empty()).unwrap_or_else(|| "us-east-1".into()),
            bucket: get("bucket"),
            endpoint: Some(get("endpoint")).filter(|e| !e.is_empty()),
            url: Some(get("url")).filter(|u| !u.is_empty()),
            path_style: rustvel_core::config::get_or(&format!("filesystems.disks.{name}.path_style"), false),
        }),
        (_, "local") => {
            let root = get("root");
            Disk::Local { root: rustvel_core::base_path().join(root), url: Some(get("url")).filter(|u| !u.is_empty()) }
        }
        ("public", _) => Disk::Local { root: base.join("public"), url: Some("/storage".into()) },
        _ => Disk::Local { root: base, url: None },
    }
}

/// The disk named by `filesystems.default` (`local` unless set).
pub fn default_disk() -> Disk {
    disk(&rustvel_core::config::get_or("filesystems.default", "local".to_string()))
}

pub fn local() -> Disk {
    disk("local")
}

/// Refuses paths that would leave the disk: `..`, absolute paths.
fn clean(path: &str) -> io::Result<&str> {
    let rel = Path::new(path);
    if path.is_empty() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("`{path}` isn't a path on this disk")));
    }
    Ok(path)
}

impl Disk {
    pub async fn put(&self, path: &str, contents: impl AsRef<[u8]>) -> io::Result<()> {
        let path = clean(path)?;
        match self {
            Self::Local { root, .. } => {
                let full = root.join(path);
                if let Some(dir) = full.parent() {
                    tokio::fs::create_dir_all(dir).await?;
                }
                tokio::fs::write(full, contents).await
            }
            Self::S3(s3) => s3.put(path, contents.as_ref().to_vec()).await,
        }
    }

    pub async fn get(&self, path: &str) -> io::Result<Vec<u8>> {
        let path = clean(path)?;
        match self {
            Self::Local { root, .. } => tokio::fs::read(root.join(path)).await,
            Self::S3(s3) => s3.get(path).await,
        }
    }

    pub async fn exists(&self, path: &str) -> bool {
        self.size(path).await.is_ok()
    }

    pub async fn size(&self, path: &str) -> io::Result<u64> {
        let path = clean(path)?;
        match self {
            Self::Local { root, .. } => Ok(tokio::fs::metadata(root.join(path)).await?.len()),
            Self::S3(s3) => s3.size(path).await,
        }
    }

    pub async fn delete(&self, path: &str) -> io::Result<()> {
        let path = clean(path)?;
        match self {
            Self::Local { root, .. } => tokio::fs::remove_file(root.join(path)).await,
            Self::S3(s3) => s3.delete(path).await,
        }
    }

    /// The files directly inside `dir` (`""` for the top), as paths from the disk's root.
    pub async fn files(&self, dir: &str) -> io::Result<Vec<String>> {
        let dir = dir.trim_matches('/');
        if !dir.is_empty() {
            clean(dir)?;
        }
        let mut out = match self {
            Self::Local { root, .. } => {
                let mut out = Vec::new();
                let mut entries =
                    tokio::fs::read_dir(if dir.is_empty() { root.clone() } else { root.join(dir) }).await?;
                while let Some(entry) = entries.next_entry().await? {
                    if entry.file_type().await?.is_file() {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        out.push(if dir.is_empty() { name } else { format!("{dir}/{name}") });
                    }
                }
                out
            }
            Self::S3(s3) => s3.list(dir).await?,
        };
        out.sort();
        Ok(out)
    }

    /// The public URL: `/storage/...` on the `public` disk, the bucket's URL on S3. `None` for private local disks.
    pub fn url(&self, path: &str) -> Option<String> {
        let path = path.trim_start_matches('/');
        match self {
            Self::Local { url, .. } => Some(format!("{}/{path}", url.as_ref()?.trim_end_matches('/'))),
            Self::S3(s3) => Some(s3.public_url(path)),
        }
    }

    /// A link that works for `seconds` without making the file public (S3 only).
    pub fn temporary_url(&self, path: &str, seconds: u64) -> io::Result<String> {
        match self {
            Self::S3(s3) => Ok(s3.presigned_get(clean(path)?, seconds, &rustvel_core::time::DateTime::now())),
            Self::Local { .. } => Err(io::Error::new(io::ErrorKind::Unsupported, "temporary URLs need an S3 disk")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_disk() {
        let root = std::env::temp_dir().join(format!("rustvel-disk-{}", std::process::id()));
        let disk = Disk::Local { root: root.clone(), url: Some("/files".into()) };
        disk.put("a/b.txt", "hi").await.unwrap();
        assert_eq!(disk.get("a/b.txt").await.unwrap(), b"hi");
        assert_eq!(disk.size("a/b.txt").await.unwrap(), 2);
        assert_eq!(disk.files("a").await.unwrap(), ["a/b.txt"]);
        assert_eq!(disk.url("a/b.txt").as_deref(), Some("/files/a/b.txt"));
        assert!(disk.put("../x", "no").await.is_err());
        assert!(disk.get("/etc/passwd").await.is_err());
        disk.delete("a/b.txt").await.unwrap();
        assert!(!disk.exists("a/b.txt").await);
        let _ = std::fs::remove_dir_all(root);
    }
}
