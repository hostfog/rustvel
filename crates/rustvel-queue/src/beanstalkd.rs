//! Beanstalkd as a queue driver, over its plain-text protocol.
//!
//! ```toml
//! # config/queue.toml
//! driver = "beanstalkd"
//! [beanstalkd]
//! host = "127.0.0.1"
//! port = 11300
//! ```
//!
//! A reserved job goes back to the queue by itself if the worker dies: after `queue.retry_after` seconds.

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use crate::BoxError;

pub(crate) struct Conn {
    stream: BufReader<TcpStream>,
}

pub(crate) struct Reserved {
    pub(crate) id: u64,
    pub(crate) body: String,
}

impl Conn {
    pub(crate) async fn open(tube: &str) -> Result<Self, BoxError> {
        let host: String = rustvel_core::config::get_or("queue.beanstalkd.host", "127.0.0.1".to_string());
        let port: u16 = rustvel_core::config::get_or("queue.beanstalkd.port", 11300);
        let stream = TcpStream::connect((host.as_str(), port)).await?;
        let mut conn = Self { stream: BufReader::new(stream) };
        conn.command(&format!("use {tube}"), "USING").await?;
        conn.command(&format!("watch {tube}"), "WATCHING").await?;
        if tube != "default" {
            conn.command("ignore default", "WATCHING").await?;
        }
        Ok(conn)
    }

    async fn line(&mut self) -> Result<String, BoxError> {
        let mut line = String::new();
        if self.stream.read_line(&mut line).await? == 0 {
            return Err("beanstalkd closed the connection".into());
        }
        Ok(line.trim_end().to_string())
    }

    async fn send(&mut self, command: &str, data: Option<&[u8]>) -> Result<String, BoxError> {
        let stream = self.stream.get_mut();
        stream.write_all(format!("{command}\r\n").as_bytes()).await?;
        if let Some(data) = data {
            stream.write_all(data).await?;
            stream.write_all(b"\r\n").await?;
        }
        self.line().await
    }

    async fn command(&mut self, command: &str, expect: &str) -> Result<String, BoxError> {
        let reply = self.send(command, None).await?;
        if reply.starts_with(expect) {
            Ok(reply)
        } else {
            Err(format!("beanstalkd: `{command}` answered `{reply}`").into())
        }
    }

    async fn body(&mut self, bytes: usize) -> Result<String, BoxError> {
        let mut data = vec![0; bytes + 2];
        self.stream.read_exact(&mut data).await?;
        data.truncate(bytes);
        Ok(String::from_utf8(data)?)
    }

    pub(crate) async fn put(&mut self, body: &str, delay: u64, ttr: u64) -> Result<u64, BoxError> {
        let reply = self.send(&format!("put 1024 {delay} {ttr} {}", body.len()), Some(body.as_bytes())).await?;
        reply
            .strip_prefix("INSERTED ")
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| format!("beanstalkd: put answered `{reply}`").into())
    }

    pub(crate) async fn reserve(&mut self) -> Result<Option<Reserved>, BoxError> {
        let reply = self.send("reserve-with-timeout 0", None).await?;
        if reply == "TIMED_OUT" || reply == "DEADLINE_SOON" {
            return Ok(None);
        }
        let mut parts = reply.split(' ');
        match (parts.next(), parts.next().and_then(|i| i.parse().ok()), parts.next().and_then(|b| b.parse().ok())) {
            (Some("RESERVED"), Some(id), Some(bytes)) => Ok(Some(Reserved { id, body: self.body(bytes).await? })),
            _ => Err(format!("beanstalkd: reserve answered `{reply}`").into()),
        }
    }

    /// How many times the job has been reserved, this time included.
    pub(crate) async fn reserves(&mut self, id: u64) -> Result<i64, BoxError> {
        let reply = self.send(&format!("stats-job {id}"), None).await?;
        let bytes: usize =
            reply.strip_prefix("OK ").and_then(|b| b.parse().ok()).ok_or("beanstalkd: stats-job failed")?;
        let yaml = self.body(bytes).await?;
        Ok(yaml.lines().find_map(|l| l.strip_prefix("reserves: ")).and_then(|n| n.trim().parse().ok()).unwrap_or(1))
    }

    pub(crate) async fn delete(&mut self, id: u64) -> Result<(), BoxError> {
        self.command(&format!("delete {id}"), "DELETED").await.map(|_| ())
    }

    pub(crate) async fn release(&mut self, id: u64, delay: u64) -> Result<(), BoxError> {
        self.command(&format!("release {id} 1024 {delay}"), "RELEASED").await.map(|_| ())
    }

    pub(crate) async fn ready(&mut self, tube: &str) -> Result<i64, BoxError> {
        let reply = self.send(&format!("stats-tube {tube}"), None).await?;
        let Some(bytes) = reply.strip_prefix("OK ").and_then(|b| b.parse().ok()) else { return Ok(0) };
        let yaml = self.body(bytes).await?;
        Ok(yaml
            .lines()
            .find_map(|l| l.strip_prefix("current-jobs-ready: "))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(0))
    }

    /// Deletes every ready, delayed and buried job on the tube.
    pub(crate) async fn clear(&mut self) -> Result<u64, BoxError> {
        let mut gone = 0;
        for peek in ["peek-ready", "peek-delayed", "peek-buried"] {
            loop {
                let reply = self.send(peek, None).await?;
                let mut parts = reply.split(' ');
                let (Some("FOUND"), Some(id), Some(bytes)) = (
                    parts.next(),
                    parts.next().and_then(|i| i.parse().ok()),
                    parts.next().and_then(|b| b.parse().ok()),
                ) else {
                    break;
                };
                self.body(bytes).await?;
                self.delete(id).await?;
                gone += 1;
            }
        }
        Ok(gone)
    }
}
