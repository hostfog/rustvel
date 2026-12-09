# Cache, events and queues

## Cache

`config/cache.toml`: `store = "file"` (shared by every process on the server), `"redis"` (shared by every server) or `"memory"` (this process only).

```rust
cache::put("stats", &stats, 300).await;                // seconds; 0 = until removed
let stats: Option<Stats> = cache::get("stats").await;
let stats = cache::remember("stats", 300, || async { compute().await }).await;
let stats = cache::try_remember("stats", 300, || async { compute().await }).await?;
cache::forever("settings", &settings).await;
cache::add("once", true, 60).await;                    // only if missing
cache::forget("stats").await;
cache::increment("visits", 1).await;
cache::flush().await;

if let Some(lock) = cache::lock("nightly-report", 600).await {
    build_report().await;
    lock.release().await;
}
```

## Events

```rust
#[derive(Clone)]
pub struct OrderShipped { pub order_id: i64 }

// routes/console.rs (runs at start)
event::listen(|e: OrderShipped| async move { notify_customer(e.order_id).await });

// anywhere
event::dispatch(OrderShipped { order_id: 7 }).await;
```

Listeners run in order. One that returns an error is logged and the rest still run. For slow work, have the listener dispatch a job.

## Queues

```sh
rustvel make:job ProcessPodcast
```

```rust
#[derive(Serialize, Deserialize)]
pub struct ProcessPodcast { pub podcast_id: i64 }

impl Job for ProcessPodcast {
    const NAME: &'static str = "process_podcast";   // stored with the job: keep it stable

    async fn handle(self) -> JobResult {
        let podcast = Podcast::find_or_fail(self.podcast_id).await?;
        // ...
        Ok(())
    }

    fn tries() -> u32 { 3 }       // default 3
    fn backoff() -> u64 { 30 }    // seconds between tries, default 10
    fn queue() -> &'static str { "media" }
}
```

Register each job at start, in `routes/console.rs`: `queue::register::<ProcessPodcast>();`

```rust
ProcessPodcast { podcast_id: 1 }.dispatch().await?;
ProcessPodcast { podcast_id: 1 }.dispatch_after(600).await?;   // in 10 minutes
```

`config/queue.toml`: `driver = "sync"` runs jobs straight away (good for development); `driver = "database"` stores them in the `jobs` table and `driver = "redis"` in Redis, for workers:

```sh
rustvel queue:work [--queue media] [--sleep 3] [--once]
rustvel queue:failed
rustvel queue:retry all        # or a failed job's id
rustvel queue:flush
```

Several workers can run at once: each job is claimed by one. A job whose worker died is tried again after `queue.retry_after` seconds (90). After its last try a job moves to `failed_jobs` with the error.

## Queued listeners and subscribers

Slow listeners belong on the queue. `listen_queued` turns the event into a job:

```rust
event::listen_queued(|e: OrderShipped| SendShipmentNotice { order_id: e.order_id });
```

A subscriber groups listeners:

```rust
pub struct UserEvents;

impl event::Subscriber for UserEvents {
    fn subscribe() {
        event::listen(|e: Registered| async move { /* ... */ });
        event::listen_queued(|e: Registered| SendWelcome { user_id: e.user_id });
    }
}

event::subscribe::<UserEvents>();
```

## Chains

Jobs that run one after another. A failure stops the rest.

```rust
Chain::new().then(ResizePhoto { id }).then(PublishPhoto { id }).then(NotifyFollowers { id }).dispatch().await?;
```

## Batches

Many jobs tracked together, in the `job_batches` table:

```rust
let id = Batch::new("import users")
    .add(ImportRow { line: 1 })
    .add(ImportRow { line: 2 })
    .dispatch()
    .await?;

let batch = queue::batch(id).await?.unwrap();
println!("{}% done, {} failed", batch.progress(), batch.failed);
```

A failed job in a batch is counted; the others still run.

## Rate-limited jobs

```rust
impl Job for CallPartnerApi {
    const NAME: &'static str = "call_partner_api";
    fn rate_limit() -> Option<(i64, u64)> { Some((10, 60)) }   // ten a minute, across all workers
    async fn handle(self) -> JobResult { /* ... */ Ok(()) }
}
```

Jobs over the limit go back on the queue for the next window, without using up a try. The count lives in the
cache, so use a shared cache (Redis) with several workers.

## Amazon SQS

```toml
# config/queue.toml
driver = "sqs"

[sqs]
key = "${AWS_ACCESS_KEY_ID:}"
secret = "${AWS_SECRET_ACCESS_KEY:}"
region = "${AWS_DEFAULT_REGION:us-east-1}"
prefix = "https://sqs.eu-west-2.amazonaws.com/123456789012"
```

The queue name goes on the end of `prefix`. SQS counts the tries; delays are up to 15 minutes.

## Beanstalkd

```toml
# config/queue.toml
driver = "beanstalkd"

[beanstalkd]
host = "127.0.0.1"
port = 11300
```

Each queue is a tube. A job a worker was running goes back by itself after `queue.retry_after` seconds if the
worker dies.
