//! A small S3 client: put, get, head, delete, list and presigned links, signed with AWS Signature Version 4.

use std::io;
use std::sync::OnceLock;

use hmac::{Hmac, Mac};
use rustvel_core::time::DateTime;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct S3 {
    pub key: String,
    pub secret: String,
    pub region: String,
    pub bucket: String,
    /// `https://<account>.r2.cloudflarestorage.com`, `http://127.0.0.1:9000`... `None` for AWS.
    pub endpoint: Option<String>,
    pub url: Option<String>,
    pub path_style: bool,
}

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256(data: &[u8]) -> String {
    hex(Sha256::digest(data))
}

pub(crate) fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// RFC 3986 encoding as S3 wants it; `/` kept in paths.
pub fn encode(text: &str, keep_slash: bool) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            b'/' if keep_slash => "/".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn amz_date(t: &DateTime) -> (String, String) {
    let date = format!("{:04}{:02}{:02}", t.year, t.month, t.day);
    (format!("{date}T{:02}{:02}{:02}Z", t.hour, t.minute, t.second), date)
}

fn io_err(err: impl std::fmt::Display) -> io::Error {
    io::Error::other(err.to_string())
}

impl S3 {
    /// `(scheme://host, path prefix)` for this bucket.
    fn base(&self) -> (String, String) {
        match &self.endpoint {
            Some(endpoint) if self.path_style => {
                (endpoint.trim_end_matches('/').to_string(), format!("/{}", self.bucket))
            }
            Some(endpoint) => {
                let (scheme, host) = endpoint.split_once("://").unwrap_or(("https", endpoint));
                (format!("{scheme}://{}.{}", self.bucket, host.trim_end_matches('/')), String::new())
            }
            None if self.path_style => {
                (format!("https://s3.{}.amazonaws.com", self.region), format!("/{}", self.bucket))
            }
            None => (format!("https://{}.s3.{}.amazonaws.com", self.bucket, self.region), String::new()),
        }
    }

    fn host(base: &str) -> &str {
        base.split_once("://").map_or(base, |(_, h)| h)
    }

    fn scope(&self, date: &str) -> String {
        format!("{date}/{}/s3/aws4_request", self.region)
    }

    fn signing_key(&self, date: &str) -> Vec<u8> {
        let k = hmac(format!("AWS4{}", self.secret).as_bytes(), date);
        let k = hmac(&k, &self.region);
        let k = hmac(&k, "s3");
        hmac(&k, "aws4_request")
    }

    /// The `Authorization` header for a request. `headers` are lowercase `(name, value)` pairs, `host` included.
    pub fn authorization(
        &self,
        method: &str,
        path: &str,
        query: &str,
        headers: &[(String, String)],
        payload_hash: &str,
        at: &DateTime,
    ) -> String {
        let (stamp, date) = amz_date(at);
        let mut headers = headers.to_vec();
        headers.sort();
        let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
        let signed: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
        let signed = signed.join(";");
        let request = format!("{method}\n{path}\n{query}\n{canonical_headers}\n{signed}\n{payload_hash}");
        let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{}\n{}", self.scope(&date), sha256(request.as_bytes()));
        let signature = hex(hmac(&self.signing_key(&date), &to_sign));
        format!(
            "AWS4-HMAC-SHA256 Credential={}/{},SignedHeaders={signed},Signature={signature}",
            self.key,
            self.scope(&date)
        )
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &str,
        body: Vec<u8>,
    ) -> io::Result<reqwest::Response> {
        let (base, prefix) = self.base();
        let full_path = format!("{prefix}/{}", encode(path, true));
        let full_path = if full_path.is_empty() { "/".to_string() } else { full_path };
        let now = DateTime::now();
        let (stamp, _) = amz_date(&now);
        let payload = if body.is_empty() { EMPTY_SHA256.to_string() } else { sha256(&body) };
        let headers = vec![
            ("host".to_string(), Self::host(&base).to_string()),
            ("x-amz-content-sha256".to_string(), payload.clone()),
            ("x-amz-date".to_string(), stamp.clone()),
        ];
        let auth = self.authorization(method.as_str(), &full_path, query, &headers, &payload, &now);
        let url = if query.is_empty() { format!("{base}{full_path}") } else { format!("{base}{full_path}?{query}") };
        let res = client()
            .request(method, url)
            .header("x-amz-content-sha256", payload)
            .header("x-amz-date", stamp)
            .header("authorization", auth)
            .body(body)
            .send()
            .await
            .map_err(io_err)?;
        match res.status().as_u16() {
            200..=299 => Ok(res),
            404 => Err(io::Error::new(io::ErrorKind::NotFound, format!("{path} not found"))),
            code => {
                let text = res.text().await.unwrap_or_default();
                Err(io_err(format!("S3 answered {code}: {}", text.chars().take(300).collect::<String>())))
            }
        }
    }

    /// Makes the bucket. Mostly for tests and local S3 servers.
    pub async fn create_bucket(&self) -> io::Result<()> {
        self.send(reqwest::Method::PUT, "", "", Vec::new()).await.map(|_| ())
    }

    pub async fn put(&self, path: &str, body: Vec<u8>) -> io::Result<()> {
        self.send(reqwest::Method::PUT, path, "", body).await.map(|_| ())
    }

    pub async fn get(&self, path: &str) -> io::Result<Vec<u8>> {
        let res = self.send(reqwest::Method::GET, path, "", Vec::new()).await?;
        Ok(res.bytes().await.map_err(io_err)?.to_vec())
    }

    pub async fn size(&self, path: &str) -> io::Result<u64> {
        let res = self.send(reqwest::Method::HEAD, path, "", Vec::new()).await?;
        Ok(res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).unwrap_or(0))
    }

    pub async fn delete(&self, path: &str) -> io::Result<()> {
        self.send(reqwest::Method::DELETE, path, "", Vec::new()).await.map(|_| ())
    }

    /// Keys directly under `dir`, via ListObjectsV2 (all pages).
    pub async fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            // Query parameters sorted by name, as the signature needs.
            let mut params =
                vec![("delimiter", "/".to_string()), ("list-type", "2".to_string()), ("prefix", prefix.clone())];
            if let Some(t) = &token {
                params.push(("continuation-token", t.clone()));
            }
            params.sort();
            let query: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", encode(v, false))).collect();
            let res = self.send(reqwest::Method::GET, "", &query.join("&"), Vec::new()).await?;
            let xml = res.text().await.map_err(io_err)?;
            keys.extend(tags(&xml, "Key"));
            token = tags(&xml, "NextContinuationToken").into_iter().next();
            if token.is_none() {
                return Ok(keys);
            }
        }
    }

    pub fn public_url(&self, path: &str) -> String {
        match &self.url {
            Some(url) => format!("{}/{}", url.trim_end_matches('/'), encode(path, true)),
            None => {
                let (base, prefix) = self.base();
                format!("{base}{prefix}/{}", encode(path, true))
            }
        }
    }

    /// A presigned GET link valid for `seconds` from `at`.
    pub fn presigned_get(&self, path: &str, seconds: u64, at: &DateTime) -> String {
        let (base, prefix) = self.base();
        let full_path = format!("{prefix}/{}", encode(path, true));
        let (stamp, date) = amz_date(at);
        let credential = format!("{}/{}", self.key, self.scope(&date));
        let query = format!(
            "X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential={}&X-Amz-Date={stamp}&X-Amz-Expires={}&X-Amz-SignedHeaders=host",
            encode(&credential, false),
            seconds.min(604_800)
        );
        let request = format!("GET\n{full_path}\n{query}\nhost:{}\n\nhost\nUNSIGNED-PAYLOAD", Self::host(&base));
        let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{}\n{}", self.scope(&date), sha256(request.as_bytes()));
        let signature = hex(hmac(&self.signing_key(&date), &to_sign));
        format!("{base}{full_path}?{query}&X-Amz-Signature={signature}")
    }
}

/// The text of every `<tag>...</tag>` in a small XML reply.
fn tags(xml: &str, tag: &str) -> Vec<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find(&close) else { break };
        out.push(
            after[..end]
                .replace("&amp;", "&")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&quot;", "\"")
                .replace("&apos;", "'"),
        );
        rest = &after[end + close.len()..];
    }
    out
}

/// AWS Signature Version 4 for any service (`s3`, `sqs`...): the `Authorization` header value.
/// `headers` are lowercase `(name, value)` pairs, `host` and `x-amz-date` included.
#[allow(clippy::too_many_arguments)]
pub fn sign_v4(
    key: &str,
    secret: &str,
    region: &str,
    service: &str,
    method: &str,
    path: &str,
    query: &str,
    headers: &[(String, String)],
    payload_hash: &str,
    at: &DateTime,
) -> String {
    let (stamp, date) = amz_date(at);
    let mut headers = headers.to_vec();
    headers.sort();
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let signed: Vec<&str> = headers.iter().map(|(k, _)| k.as_str()).collect();
    let signed = signed.join(";");
    let request = format!("{method}\n{path}\n{query}\n{canonical_headers}\n{signed}\n{payload_hash}");
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", sha256(request.as_bytes()));
    let k = hmac(format!("AWS4{secret}").as_bytes(), &date);
    let k = hmac(&k, region);
    let k = hmac(&k, service);
    let k = hmac(&k, "aws4_request");
    format!("AWS4-HMAC-SHA256 Credential={key}/{scope},SignedHeaders={signed},Signature={}", hex(hmac(&k, &to_sign)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> S3 {
        S3 {
            key: "AKIAIOSFODNN7EXAMPLE".into(),
            secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            region: "us-east-1".into(),
            bucket: "examplebucket".into(),
            endpoint: None,
            url: None,
            path_style: false,
        }
    }

    /// The GET Object example from AWS's Signature Version 4 documentation.
    #[test]
    fn matches_the_aws_example() {
        let at = DateTime::parse("2013-05-24 00:00:00").unwrap();
        let headers = vec![
            ("host".to_string(), "examplebucket.s3.amazonaws.com".to_string()),
            ("range".to_string(), "bytes=0-9".to_string()),
            ("x-amz-content-sha256".to_string(), EMPTY_SHA256.to_string()),
            ("x-amz-date".to_string(), "20130524T000000Z".to_string()),
        ];
        let auth = example().authorization("GET", "/test.txt", "", &headers, EMPTY_SHA256, &at);
        assert!(auth.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{auth}");
    }

    /// The presigned URL example from the same documentation.
    #[test]
    fn presigned_url_matches_the_aws_example() {
        let at = DateTime::parse("2013-05-24 00:00:00").unwrap();
        let mut s3 = example();
        s3.endpoint = Some("https://s3.amazonaws.com".into()); // the example's host: examplebucket.s3.amazonaws.com
        let url = s3.presigned_get("test.txt", 86400, &at);
        assert!(
            url.ends_with("X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"),
            "{url}"
        );
    }

    #[test]
    fn reads_list_replies() {
        let xml = "<ListBucketResult><Contents><Key>a/1.png</Key></Contents><Contents><Key>a/b&amp;c.txt</Key></Contents></ListBucketResult>";
        assert_eq!(tags(xml, "Key"), ["a/1.png", "a/b&c.txt"]);
    }
}
