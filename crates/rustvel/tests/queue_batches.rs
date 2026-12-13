//! Batch bookkeeping on the database driver, with SQLite in memory.

use std::sync::atomic::{AtomicBool, Ordering};

use rustvel::prelude::*;

static BREAK: AtomicBool = AtomicBool::new(true);

#[derive(Serialize, Deserialize)]
struct Flaky;

impl Job for Flaky {
    const NAME: &'static str = "flaky";
    fn tries() -> u32 {
        1
    }
    async fn handle(self) -> JobResult {
        if BREAK.load(Ordering::SeqCst) {
            return Err("down".into());
        }
        Ok(())
    }
}

#[tokio::test]
async fn a_retried_batch_job_is_counted_once() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([("queue", "driver = \"database\"")]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(queue::JobsTables)]).await.unwrap();
    queue::register::<Flaky>();

    let id = Batch::new("flaky").add(Flaky).dispatch().await.unwrap();
    while queue::work_once("default").await.unwrap() != queue::Outcome::Empty {}
    let b = queue::batch(id).await.unwrap().unwrap();
    assert_eq!((b.pending, b.failed, b.finished), (0, 1, true));

    // retried and fixed: no longer a failure, and not finished twice
    BREAK.store(false, Ordering::SeqCst);
    assert_eq!(queue::retry(None).await.unwrap(), 1);
    while queue::work_once("default").await.unwrap() != queue::Outcome::Empty {}
    let b = queue::batch(id).await.unwrap().unwrap();
    assert_eq!((b.pending, b.failed, b.finished), (0, 0, true));
}
