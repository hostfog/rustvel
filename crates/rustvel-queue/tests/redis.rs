//! Runs only with `RUSTVEL_TEST_REDIS_URL` set.

use std::sync::atomic::{AtomicU32, Ordering};

use rustvel_queue::{register, retry, work_once, Dispatch, Job, JobResult, JobsTables, Outcome};
use serde::{Deserialize, Serialize};

static RUNS: AtomicU32 = AtomicU32::new(0);

#[derive(Serialize, Deserialize)]
struct Flaky {
    fail_times: u32,
}

impl Job for Flaky {
    const NAME: &'static str = "flaky";
    async fn handle(self) -> JobResult {
        let n = RUNS.fetch_add(1, Ordering::SeqCst) + 1;
        if n <= self.fail_times {
            return Err(format!("failure {n}").into());
        }
        Ok(())
    }
    fn tries() -> u32 {
        2
    }
    fn backoff() -> u64 {
        0
    }
}

#[tokio::test]
async fn redis_driver() {
    let Ok(url) = std::env::var("RUSTVEL_TEST_REDIS_URL") else { return };
    rustvel_core::config::set(rustvel_core::Config::from_sections([
        ("queue", "driver = \"redis\""),
        ("redis", &format!("url = \"{url}\"\nprefix = \"qt{}:\"", std::process::id())),
    ]));
    rustvel_db::connect("sqlite::memory:").await.unwrap();
    rustvel_db::migrate::run(&[Box::new(JobsTables)]).await.unwrap();
    register::<Flaky>();

    Flaky { fail_times: 1 }.dispatch().await.unwrap();
    assert!(matches!(work_once("default").await.unwrap(), Outcome::Retrying(_)));
    assert!(matches!(work_once("default").await.unwrap(), Outcome::Done(_)));
    assert_eq!(work_once("default").await.unwrap(), Outcome::Empty);

    RUNS.store(0, Ordering::SeqCst);
    Flaky { fail_times: 5 }.dispatch().await.unwrap();
    work_once("default").await.unwrap();
    assert!(matches!(work_once("default").await.unwrap(), Outcome::Failed(_)));
    assert_eq!(rustvel_db::table("failed_jobs").count().await.unwrap(), 1);
    assert_eq!(retry(None).await.unwrap(), 1);

    Flaky { fail_times: 0 }.dispatch_after(3600).await.unwrap();
    RUNS.store(100, Ordering::SeqCst);
    assert!(matches!(work_once("default").await.unwrap(), Outcome::Done(_)), "the retried job runs");
    assert_eq!(work_once("default").await.unwrap(), Outcome::Empty, "the delayed one waits");
}
