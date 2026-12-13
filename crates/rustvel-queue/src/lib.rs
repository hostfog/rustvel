//! Queued jobs.
//!
//! `config/queue.toml`: `driver = "sync"` runs jobs straight away (the default); `database` keeps them in the `jobs`
//! table, `redis` in Redis lists, `sqs` on Amazon SQS and `beanstalkd` in Beanstalkd, for `queue:work` to run. Failed jobs always go to the
//! `failed_jobs` table.
//!
//! ```ignore
//! #[derive(Serialize, Deserialize)]
//! pub struct SendWelcome { pub user_id: i64 }
//!
//! impl Job for SendWelcome {
//!     const NAME: &'static str = "send_welcome";
//!     async fn handle(self) -> JobResult {
//!         let user = User::find_or_fail(self.user_id).await?;
//!         Mail::to(&user.email).send(Welcome::new(&user)).await?;
//!         Ok(())
//!     }
//! }
//!
//! // at boot: queue::register::<SendWelcome>();
//! SendWelcome { user_id: user.id }.dispatch().await?;
//!
//! // one after another; a failure stops the rest
//! Chain::new().then(ResizePhoto { id }).then(PublishPhoto { id }).dispatch().await?;
//!
//! // many at once, tracked together
//! let id = Batch::new("import").add(ImportRow { n: 1 }).add(ImportRow { n: 2 }).dispatch().await?;
//! let progress = queue::batch(id).await?; // total, pending, failed, finished
//! ```

mod beanstalkd;
mod sqs;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use rustvel_db::{table, Migration, Schema};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

pub use sqs::create_queue as sqs_create_queue;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
pub type JobResult = Result<(), BoxError>;

pub trait Job: Serialize + DeserializeOwned + Send + Sync + 'static {
    /// A stable name, stored with the job: keep it the same across releases.
    const NAME: &'static str;

    fn handle(self) -> impl Future<Output = JobResult> + Send;

    /// How many times to try before it counts as failed.
    fn tries() -> u32 {
        3
    }

    /// Seconds to wait before trying again.
    fn backoff() -> u64 {
        10
    }

    fn queue() -> &'static str {
        "default"
    }

    /// At most `(jobs, seconds)` across all workers: `Some((10, 60))` runs ten a minute and puts the rest back.
    fn rate_limit() -> Option<(i64, u64)> {
        None
    }
}

/// A job as it's stored on a queue.
fn payload_of<J: Job>(job: &J) -> Value {
    json!({
        "job": J::NAME,
        "data": job,
        "tries": J::tries(),
        "backoff": J::backoff(),
        "queue": J::queue(),
        "rate_limit": J::rate_limit(),
    })
}

type Handler = Arc<dyn Fn(Value) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

static REGISTRY: RwLock<Option<HashMap<&'static str, Handler>>> = RwLock::new(None);

/// Lets the worker run jobs of type `J`. Call it at boot for every job type.
pub fn register<J: Job>() {
    let handler: Handler = Arc::new(|data| {
        Box::pin(async move {
            let job: J = serde_json::from_value(data).map_err(|e| format!("couldn't read the job: {e}"))?;
            job.handle().await.map_err(|e| e.to_string())
        })
    });
    REGISTRY.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(J::NAME, handler);
}

fn handler(name: &str) -> Option<Handler> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(name).cloned()
}

static FAKE: Mutex<Option<Vec<Value>>> = Mutex::new(None);

fn driver() -> String {
    if FAKE.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return "fake".into();
    }
    rustvel_core::config::get_or("queue.driver", "sync".to_string())
}

fn redis_key(queue: &str, part: &str) -> String {
    rustvel_redis::key(&format!("queues:{queue}{part}"))
}

type Listener = fn(&str, &Value, &str);

static LISTENERS: RwLock<Vec<Listener>> = RwLock::new(Vec::new());

/// Calls `f(queue, payload, what)` when a job is queued (`"queued"`) and when one runs (`"done"`,
/// `"error"` for a try that failed, `"released"` when over its rate limit). For metrics and the inspector.
pub fn listen(f: Listener) {
    LISTENERS.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

fn notify(queue: &str, payload: &Value, what: &str) {
    LISTENERS.read().unwrap_or_else(|e| e.into_inner()).iter().for_each(|f| f(queue, payload, what));
}

/// Jobs finished in each of the last `minutes` minutes, oldest first (needs a shared cache to count across
/// workers).
pub async fn throughput(minutes: i64) -> Vec<i64> {
    let now = rustvel_core::time::unix() / 60;
    let mut out = Vec::new();
    for minute in (now - minutes + 1)..=now {
        out.push(rustvel_cache::get::<i64>(&format!("queue-metrics:{minute}")).await.unwrap_or(0));
    }
    out
}

async fn count_finished() {
    let minute = rustvel_core::time::unix() / 60;
    rustvel_cache::hit(&format!("queue-metrics:{minute}"), 7200).await;
}

/// Puts a job's payload on a queue, now or after `delay` seconds.
async fn push(queue: &str, payload: Value, delay: u64) -> Result<(), BoxError> {
    notify(queue, &payload, "queued");
    push_quietly(queue, payload, delay).await
}

async fn push_quietly(queue: &str, mut payload: Value, delay: u64) -> Result<(), BoxError> {
    let now = rustvel_core::time::unix();
    match driver().as_str() {
        "fake" => {
            if let Some(pushed) = FAKE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                pushed.push(payload);
            }
            Ok(())
        }
        "sync" => match run_payload(&payload).await {
            Ok(()) => after_success(&payload).await,
            Err(Fail::Release(_)) => Err(format!("job {} is over its rate limit", payload["job"]).into()),
            Err(Fail::Error(err)) => {
                after_failure(&payload).await;
                Err(err.into())
            }
        },
        "sqs" => sqs::send(queue, &payload.to_string(), delay).await,
        "beanstalkd" => {
            let ttr: u64 = rustvel_core::config::get_or("queue.retry_after", 90);
            beanstalkd::Conn::open(queue).await?.put(&payload.to_string(), delay, ttr).await.map(|_| ())
        }
        "redis" => {
            use rustvel_redis::AsyncCommands;
            let mut conn = rustvel_redis::connection().await?;
            let id: i64 = conn.incr(rustvel_redis::key("queues:next_id"), 1).await?;
            payload["id"] = id.into();
            payload["attempts"] = 0.into();
            let text = payload.to_string();
            if delay > 0 {
                let _: () = conn.zadd(redis_key(queue, ":delayed"), text, now + delay as i64).await?;
            } else {
                let _: () = conn.rpush(redis_key(queue, ""), text).await?;
            }
            Ok(())
        }
        _ => {
            table("jobs")
                .insert(json!({
                    "queue": queue,
                    "payload": payload.to_string(),
                    "attempts": 0,
                    "available_at": now + delay as i64,
                    "created_at": now,
                }))
                .await?;
            Ok(())
        }
    }
}

/// Sends a job to its queue.
pub trait Dispatch: Job {
    fn dispatch(self) -> impl Future<Output = Result<(), BoxError>> + Send {
        self.dispatch_after(0)
    }

    /// Runs no sooner than `delay` seconds from now. The sync driver ignores the delay.
    fn dispatch_after(self, delay: u64) -> impl Future<Output = Result<(), BoxError>> + Send {
        async move {
            if driver() == "sync" && Self::rate_limit().is_none() {
                return self.handle().await;
            }
            push(Self::queue(), payload_of(&self), delay).await
        }
    }
}

impl<J: Job> Dispatch for J {}

/// Jobs that run one after another. Each waits for the one before it; a failure stops the rest.
#[derive(Default)]
pub struct Chain {
    jobs: Vec<Value>,
}

impl Chain {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn then<J: Job>(mut self, job: J) -> Self {
        self.jobs.push(payload_of(&job));
        self
    }

    pub async fn dispatch(self) -> Result<(), BoxError> {
        let mut jobs = self.jobs.into_iter();
        let Some(mut first) = jobs.next() else { return Ok(()) };
        first["chain"] = Value::Array(jobs.collect());
        let queue = first["queue"].as_str().unwrap_or("default").to_string();
        push(&queue, first, 0).await
    }
}

/// Jobs sent together and tracked as one, in the `job_batches` table.
pub struct Batch {
    name: String,
    jobs: Vec<Value>,
}

/// How a batch is doing.
#[derive(Debug, Clone, serde::Deserialize, Serialize)]
pub struct BatchStatus {
    pub id: i64,
    pub name: String,
    pub total: i64,
    pub pending: i64,
    pub failed: i64,
    pub finished: bool,
}

impl BatchStatus {
    /// From 0 to 100.
    pub fn progress(&self) -> i64 {
        if self.total == 0 {
            100
        } else {
            (self.total - self.pending) * 100 / self.total
        }
    }
}

impl Batch {
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), jobs: Vec::new() }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn add<J: Job>(mut self, job: J) -> Self {
        self.jobs.push(payload_of(&job));
        self
    }

    /// Sends the jobs and returns the batch's id.
    pub async fn dispatch(self) -> Result<i64, BoxError> {
        let total = self.jobs.len() as i64;
        let id = table("job_batches")
            .insert_get_id(json!({
                "name": self.name,
                "total_jobs": total,
                "pending_jobs": total,
                "failed_jobs": 0,
                "created_at": rustvel_core::time::unix(),
            }))
            .await?;
        if total == 0 {
            table("job_batches").where_("id", id).update(json!({ "finished_at": rustvel_core::time::unix() })).await?;
        }
        for mut job in self.jobs {
            job["batch_id"] = id.into();
            let queue = job["queue"].as_str().unwrap_or("default").to_string();
            // In a batch a failed job is counted, not returned: the others still run. The sync driver has already
            // counted a job that ran and failed; any other driver failed to queue it, so it will never report back.
            if let Err(err) = push(&queue, job, 0).await {
                tracing::warn!("batch {id}: {err}");
                if driver() != "sync" {
                    batch_job_done(id, false).await?;
                }
            }
        }
        Ok(id)
    }
}

/// A batch's progress.
pub async fn batch(id: i64) -> rustvel_db::Result<Option<BatchStatus>> {
    let Some(row) = table("job_batches").where_("id", id).first().await? else { return Ok(None) };
    let int = |k: &str| row.get(k).and_then(Value::as_i64).unwrap_or(0);
    Ok(Some(BatchStatus {
        id,
        name: row.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        total: int("total_jobs"),
        pending: int("pending_jobs"),
        failed: int("failed_jobs"),
        finished: row.get("finished_at").is_some_and(|v| !v.is_null()),
    }))
}

async fn batch_job_done(id: i64, ok: bool) -> rustvel_db::Result<()> {
    let sql = if ok {
        "update job_batches set pending_jobs = pending_jobs - 1 where id = ?"
    } else {
        "update job_batches set pending_jobs = pending_jobs - 1, failed_jobs = failed_jobs + 1 where id = ?"
    };
    rustvel_db::statement(sql, &[json!(id)]).await?;
    table("job_batches")
        .where_("id", id)
        .where_("pending_jobs", 0)
        .where_null("finished_at")
        .update(json!({ "finished_at": rustvel_core::time::unix() }))
        .await?;
    Ok(())
}

/// What one pass of the worker did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Empty,
    Done(i64),
    Retrying(i64),
    /// Over its rate limit; put back without using up a try.
    Released(i64),
    Failed(i64),
}

enum Fail {
    Error(String),
    /// Over the rate limit: try again in this many seconds.
    Release(u64),
}

async fn run_payload(payload: &Value) -> Result<(), Fail> {
    let result = run_payload_inner(payload).await;
    let what = match &result {
        Ok(()) => "done",
        Err(Fail::Release(_)) => "released",
        Err(Fail::Error(_)) => "error",
    };
    notify(payload["queue"].as_str().unwrap_or("default"), payload, what);
    result
}

async fn run_payload_inner(payload: &Value) -> Result<(), Fail> {
    let name = payload["job"].as_str().unwrap_or("").to_string();
    if let Some(limit) = payload["rate_limit"].as_array() {
        let max = limit.first().and_then(Value::as_i64).unwrap_or(0);
        let per = limit.get(1).and_then(Value::as_i64).unwrap_or(60).max(1);
        let now = rustvel_core::time::unix();
        let hits = rustvel_cache::hit(&format!("queue-rate:{name}:{}", now / per), per as u64).await;
        if hits > max {
            return Err(Fail::Release((per - now % per).max(1) as u64));
        }
    }
    match handler(&name) {
        Some(run) => run(payload["data"].clone()).await.map_err(Fail::Error),
        None => Err(Fail::Error(format!("no job named `{name}` is registered; call queue::register at boot"))),
    }
}

/// After a job succeeds: the next job of its chain goes out, and its batch counts it.
async fn after_success(payload: &Value) -> Result<(), BoxError> {
    if let Some(chain) = payload["chain"].as_array().filter(|c| !c.is_empty()) {
        let mut next = chain[0].clone();
        next["chain"] = Value::Array(chain[1..].to_vec());
        for key in ["batch_id", "batch_retry"] {
            if let Some(value) = payload.get(key) {
                next[key] = value.clone();
            }
        }
        let queue = next["queue"].as_str().unwrap_or("default").to_string();
        return Box::pin(push(&queue, next, 0)).await;
    }
    if let Some(id) = payload["batch_id"].as_i64() {
        if payload["batch_retry"] == true {
            // Counted as done (and failed) the first time round: now it's simply no longer a failure.
            rustvel_db::statement("update job_batches set failed_jobs = failed_jobs - 1 where id = ?", &[json!(id)])
                .await?;
        } else {
            batch_job_done(id, true).await?;
        }
    }
    Ok(())
}

async fn after_failure(payload: &Value) {
    if payload["batch_retry"] == true {
        return; // already counted as failed
    }
    if let Some(id) = payload["batch_id"].as_i64() {
        if let Err(err) = batch_job_done(id, false).await {
            tracing::error!("batch {id}: {err}");
        }
    }
}

fn other(err: BoxError) -> rustvel_db::Error {
    rustvel_db::Error::Config(err.to_string())
}

/// Runs the next job on `queue`, if there is one.
pub async fn work_once(queue: &str) -> rustvel_db::Result<Outcome> {
    let outcome = match driver().as_str() {
        "redis" => work_once_redis(queue).await?,
        "sqs" => work_once_sqs(queue).await?,
        "beanstalkd" => work_once_beanstalkd(queue).await?,
        _ => work_once_database(queue).await?,
    };
    if matches!(outcome, Outcome::Done(_) | Outcome::Failed(_)) {
        count_finished().await;
    }
    Ok(outcome)
}

async fn work_once_database(queue: &str) -> rustvel_db::Result<Outcome> {
    let now = rustvel_core::time::unix();
    let retry_after: i64 = rustvel_core::config::get_or("queue.retry_after", 90);

    // Find a candidate, then claim it with a conditional update so two workers never run the same job.
    let candidate = table("jobs")
        .where_("queue", queue)
        .where_op("available_at", "<=", now)
        .where_group(|q| q.where_null("reserved_at").or_where_op("reserved_at", "<", now - retry_after))
        .order_by("id", "asc")
        .first()
        .await?;
    let Some(row) = candidate else { return Ok(Outcome::Empty) };
    let id = row.get("id").and_then(Value::as_i64).unwrap_or(0);
    let attempts = row.get("attempts").and_then(Value::as_i64).unwrap_or(0) + 1;
    let claimed = table("jobs")
        .where_("id", id)
        .where_("attempts", attempts - 1)
        .update(json!({ "reserved_at": now, "attempts": attempts }))
        .await?;
    if claimed != 1 {
        return Ok(Outcome::Empty);
    }

    let payload_text = row.get("payload").and_then(Value::as_str).unwrap_or("{}").to_string();
    let payload: Value = serde_json::from_str(&payload_text).unwrap_or(Value::Null);
    let name = payload["job"].as_str().unwrap_or("").to_string();

    // Reclaimed from a worker that died mid-run, with every try already used: it fails now instead of running again.
    if attempts > payload["tries"].as_i64().unwrap_or(1) {
        let err = format!("the worker running try {} stopped before it finished", attempts - 1);
        fail(queue, &payload_text, &err).await?;
        table("jobs").where_("id", id).delete().await?;
        after_failure(&payload).await;
        tracing::error!("job {name} #{id} failed for good: {err}");
        return Ok(Outcome::Failed(id));
    }

    match run_payload(&payload).await {
        Ok(()) => {
            table("jobs").where_("id", id).delete().await?;
            tracing::info!("job {name} #{id} done");
            after_success(&payload).await.map_err(other)?;
            Ok(Outcome::Done(id))
        }
        Err(Fail::Release(wait)) => {
            table("jobs")
                .where_("id", id)
                .update(
                    json!({ "reserved_at": Value::Null, "available_at": now + wait as i64, "attempts": attempts - 1 }),
                )
                .await?;
            Ok(Outcome::Released(id))
        }
        Err(Fail::Error(err)) if attempts < payload["tries"].as_i64().unwrap_or(1) => {
            let backoff = payload["backoff"].as_i64().unwrap_or(10);
            table("jobs")
                .where_("id", id)
                .update(json!({ "reserved_at": Value::Null, "available_at": now + backoff }))
                .await?;
            tracing::warn!("job {name} #{id} failed (try {attempts}): {err}");
            Ok(Outcome::Retrying(id))
        }
        Err(Fail::Error(err)) => {
            fail(queue, &payload_text, &err).await?;
            table("jobs").where_("id", id).delete().await?;
            after_failure(&payload).await;
            tracing::error!("job {name} #{id} failed for good: {err}");
            Ok(Outcome::Failed(id))
        }
    }
}

async fn fail(queue: &str, payload: &str, err: &str) -> rustvel_db::Result<()> {
    table("failed_jobs")
        .insert(json!({ "queue": queue, "payload": payload, "exception": err, "failed_at": rustvel_core::time::now() }))
        .await?;
    Ok(())
}

/// Redis: due delayed jobs and jobs whose worker died move to the list; one is popped and kept in a "reserved"
/// set until it's done, so a crash leaves it to be tried again after `queue.retry_after` seconds.
async fn work_once_redis(queue: &str) -> rustvel_db::Result<Outcome> {
    let redis_err = |e: rustvel_redis::RedisError| rustvel_db::Error::Config(format!("redis: {e}"));
    let mut conn = rustvel_redis::connection().await.map_err(redis_err)?;
    let now = rustvel_core::time::unix();
    let retry_after: i64 = rustvel_core::config::get_or("queue.retry_after", 90);
    let (list, delayed, reserved) = (redis_key(queue, ""), redis_key(queue, ":delayed"), redis_key(queue, ":reserved"));

    let migrate = rustvel_redis::Script::new(
        "local items = redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', ARGV[1]) \
         for _, v in ipairs(items) do if redis.call('ZREM', KEYS[1], v) == 1 then redis.call('RPUSH', KEYS[2], v) end end \
         return #items",
    );
    for from in [&delayed, &reserved] {
        let _: i64 = migrate.key(from).key(&list).arg(now).invoke_async(&mut conn).await.map_err(redis_err)?;
    }
    let pop = rustvel_redis::Script::new(
        "local v = redis.call('LPOP', KEYS[1]) if not v then return false end \
         local j = cjson.decode(v) j['attempts'] = (j['attempts'] or 0) + 1 local r = cjson.encode(j) \
         redis.call('ZADD', KEYS[2], ARGV[1], r) return r",
    );
    let popped: Option<String> =
        pop.key(&list).key(&reserved).arg(now + retry_after).invoke_async(&mut conn).await.map_err(redis_err)?;
    let Some(text) = popped else { return Ok(Outcome::Empty) };

    let mut payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let id = payload["id"].as_i64().unwrap_or(0);
    let attempts = payload["attempts"].as_i64().unwrap_or(1);
    let result = run_payload(&payload).await;
    let _: i64 = rustvel_redis::AsyncCommands::zrem(&mut conn, &reserved, &text).await.map_err(redis_err)?;
    let later = |payload: &Value, at: i64| {
        let text = payload.to_string();
        let delayed = delayed.clone();
        async move {
            let mut conn = rustvel_redis::connection().await.map_err(redis_err)?;
            rustvel_redis::AsyncCommands::zadd::<_, _, _, ()>(&mut conn, &delayed, text, at).await.map_err(redis_err)
        }
    };
    match result {
        Ok(()) => {
            after_success(&payload).await.map_err(other)?;
            Ok(Outcome::Done(id))
        }
        Err(Fail::Release(wait)) => {
            payload["attempts"] = (attempts - 1).into();
            later(&payload, now + wait as i64).await?;
            Ok(Outcome::Released(id))
        }
        Err(Fail::Error(err)) if attempts < payload["tries"].as_i64().unwrap_or(1) => {
            later(&payload, now + payload["backoff"].as_i64().unwrap_or(10)).await?;
            tracing::warn!("job #{id} failed (try {attempts}): {err}");
            Ok(Outcome::Retrying(id))
        }
        Err(Fail::Error(err)) => {
            fail(queue, &text, &err).await?;
            after_failure(&payload).await;
            tracing::error!("job #{id} failed for good: {err}");
            Ok(Outcome::Failed(id))
        }
    }
}

/// SQS: the message stays hidden for `queue.retry_after` seconds while it runs, and SQS counts the tries.
/// Beanstalkd: the job stays reserved while it runs; beanstalkd counts the tries.
async fn work_once_beanstalkd(queue: &str) -> rustvel_db::Result<Outcome> {
    let mut conn = beanstalkd::Conn::open(queue).await.map_err(other)?;
    let Some(job) = conn.reserve().await.map_err(other)? else { return Ok(Outcome::Empty) };
    let payload: Value = serde_json::from_str(&job.body).unwrap_or(Value::Null);
    let id = job.id as i64;
    match run_payload(&payload).await {
        Ok(()) => {
            conn.delete(job.id).await.map_err(other)?;
            after_success(&payload).await.map_err(other)?;
            Ok(Outcome::Done(id))
        }
        Err(Fail::Release(wait)) => {
            conn.release(job.id, wait).await.map_err(other)?;
            Ok(Outcome::Released(id))
        }
        Err(Fail::Error(err)) => {
            let tries = conn.reserves(job.id).await.map_err(other)?;
            if tries < payload["tries"].as_i64().unwrap_or(1) {
                conn.release(job.id, payload["backoff"].as_u64().unwrap_or(10)).await.map_err(other)?;
                tracing::warn!("job {} failed (try {tries}): {err}", payload["job"]);
                return Ok(Outcome::Retrying(id));
            }
            fail(queue, &job.body, &err).await?;
            conn.delete(job.id).await.map_err(other)?;
            after_failure(&payload).await;
            Ok(Outcome::Failed(id))
        }
    }
}

async fn work_once_sqs(queue: &str) -> rustvel_db::Result<Outcome> {
    let retry_after: i64 = rustvel_core::config::get_or("queue.retry_after", 90);
    let Some(message) = sqs::receive(queue, retry_after).await.map_err(other)? else { return Ok(Outcome::Empty) };
    let payload: Value = serde_json::from_str(&message.body).unwrap_or(Value::Null);
    let id = message.receives;
    match run_payload(&payload).await {
        Ok(()) => {
            sqs::delete(queue, &message.receipt).await.map_err(other)?;
            after_success(&payload).await.map_err(other)?;
            Ok(Outcome::Done(id))
        }
        Err(Fail::Release(wait)) => {
            sqs::release(queue, &message.receipt, wait as i64).await.map_err(other)?;
            Ok(Outcome::Released(id))
        }
        Err(Fail::Error(err)) if message.receives < payload["tries"].as_i64().unwrap_or(1) => {
            sqs::release(queue, &message.receipt, payload["backoff"].as_i64().unwrap_or(10)).await.map_err(other)?;
            tracing::warn!("job {} failed (try {}): {err}", payload["job"], message.receives);
            Ok(Outcome::Retrying(id))
        }
        Err(Fail::Error(err)) => {
            fail(queue, &message.body, &err).await?;
            sqs::delete(queue, &message.receipt).await.map_err(other)?;
            after_failure(&payload).await;
            Ok(Outcome::Failed(id))
        }
    }
}

/// Runs jobs until stopped, sleeping `sleep` seconds when the queue is empty.
pub async fn work(queue: &str, sleep: u64) -> rustvel_db::Result<()> {
    tracing::info!("working the `{queue}` queue");
    // A stop request lets the job in hand finish: dropping it halfway would leave it reserved until it timed out.
    let stop = std::sync::Arc::new(tokio::sync::Notify::new());
    let stopping = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (stop, stopping) = (stop.clone(), stopping.clone());
        tokio::spawn(async move {
            rustvel_core::shutdown_signal().await;
            stopping.store(true, std::sync::atomic::Ordering::SeqCst);
            stop.notify_one();
        });
    }
    while !stopping.load(std::sync::atomic::Ordering::SeqCst) {
        if matches!(work_once(queue).await?, Outcome::Empty | Outcome::Released(_)) {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(sleep.max(1))) => {}
                () = stop.notified() => {}
            }
        }
    }
    tracing::info!("worker stopping");
    Ok(())
}

/// Moves failed jobs back onto their queue. `None` retries them all.
pub async fn retry(id: Option<i64>) -> rustvel_db::Result<u64> {
    let failed = table("failed_jobs").when(id.is_some(), |q| q.where_("id", id)).get().await?;
    for row in &failed {
        let queue = row["queue"].as_str().unwrap_or("default");
        let mut payload: Value = serde_json::from_str(row["payload"].as_str().unwrap_or("{}")).unwrap_or_default();
        if payload.get("batch_id").is_some() {
            // Its batch already counted it as finished and failed; see after_success.
            payload["batch_retry"] = true.into();
        }
        push(queue, payload, 0).await.map_err(other)?;
        table("failed_jobs").where_("id", &row["id"]).delete().await?;
    }
    Ok(failed.len() as u64)
}

/// Deletes the jobs waiting on a queue (`queue:clear`). Returns how many went, where the driver can tell.
pub async fn clear(queue: &str) -> rustvel_db::Result<u64> {
    match driver().as_str() {
        "redis" => {
            let mut conn = rustvel_redis::connection().await.map_err(|e| rustvel_db::Error::Config(e.to_string()))?;
            let mut gone = 0;
            for part in ["", ":delayed", ":reserved"] {
                let n: u64 = rustvel_redis::AsyncCommands::del(&mut conn, redis_key(queue, part))
                    .await
                    .map_err(|e| rustvel_db::Error::Config(e.to_string()))?;
                gone += n;
            }
            Ok(gone)
        }
        "sqs" => {
            sqs::purge(queue).await.map_err(other)?;
            Ok(0)
        }
        "beanstalkd" => beanstalkd::Conn::open(queue).await.map_err(other)?.clear().await.map_err(other),
        _ => table("jobs").where_("queue", queue).delete().await,
    }
}

/// How many jobs wait on a queue (database, Redis and Beanstalkd).
pub async fn size(queue: &str) -> rustvel_db::Result<i64> {
    match driver().as_str() {
        "beanstalkd" => beanstalkd::Conn::open(queue).await.map_err(other)?.ready(queue).await.map_err(other),
        "redis" => {
            let mut conn = rustvel_redis::connection().await.map_err(|e| rustvel_db::Error::Config(e.to_string()))?;
            let n: i64 = rustvel_redis::AsyncCommands::llen(&mut conn, redis_key(queue, ""))
                .await
                .map_err(|e| rustvel_db::Error::Config(e.to_string()))?;
            Ok(n)
        }
        _ => table("jobs").where_("queue", queue).count().await,
    }
}

/// From now on jobs are recorded instead of run or stored. For tests.
pub fn fake() {
    *FAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
}

/// Jobs of type `J` pushed since [`fake`].
pub fn pushed<J: Job>() -> Vec<J> {
    FAKE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .flatten()
        .filter(|p| p["job"] == J::NAME)
        .filter_map(|p| serde_json::from_value(p["data"].clone()).ok())
        .collect()
}

#[track_caller]
pub fn assert_pushed<J: Job>() {
    assert!(!pushed::<J>().is_empty(), "expected a `{}` job to be pushed", J::NAME);
}

#[track_caller]
pub fn assert_not_pushed<J: Job>() {
    assert!(pushed::<J>().is_empty(), "a `{}` job was pushed", J::NAME);
}

#[track_caller]
pub fn assert_nothing_pushed() {
    let count = FAKE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, Vec::len);
    assert_eq!(count, 0, "{count} jobs were pushed");
}

/// The `jobs`, `failed_jobs` and `job_batches` tables. Add `Box::new(queue::JobsTables)` to your migrations.
pub struct JobsTables;

impl Migration for JobsTables {
    fn name(&self) -> &'static str {
        "0001_01_01_000002_create_jobs_tables"
    }

    fn up(&self, s: &mut Schema) {
        s.create("jobs", |t| {
            t.id();
            t.string("queue", 100);
            t.text("payload");
            t.integer("attempts").default(0);
            t.big_integer("reserved_at").nullable();
            t.big_integer("available_at");
            t.big_integer("created_at");
            t.index(&["queue", "available_at"]);
        });
        s.create("failed_jobs", |t| {
            t.id();
            t.string("queue", 100);
            t.text("payload");
            t.text("exception");
            t.datetime("failed_at");
        });
        s.create("job_batches", |t| {
            t.id();
            t.string("name", 255);
            t.integer("total_jobs");
            t.integer("pending_jobs");
            t.integer("failed_jobs");
            t.big_integer("created_at");
            t.big_integer("finished_at").nullable();
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("job_batches");
        s.drop_if_exists("failed_jobs");
        s.drop_if_exists("jobs");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde::Deserialize;

    use super::*;

    static RUNS: AtomicU32 = AtomicU32::new(0);

    /// The queue, config and database are global, so the tests take turns.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
    async fn retries_then_fails_then_retries_by_hand() {
        let _turn = SERIAL.lock().await;
        rustvel_core::config::set(rustvel_core::Config::from_sections([("queue", "driver = \"database\"")]));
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
        let ours = || table("failed_jobs").where_op("exception", "like", "failure %");
        assert_eq!(ours().count().await.unwrap(), 1);

        let id = ours().first().await.unwrap().unwrap()["id"].as_i64().unwrap();
        assert_eq!(retry(Some(id)).await.unwrap(), 1);

        Flaky { fail_times: 0 }.dispatch_after(3600).await.unwrap();
        RUNS.store(100, Ordering::SeqCst);
        assert!(matches!(work_once("default").await.unwrap(), Outcome::Done(_)), "the retried job runs");
        assert_eq!(work_once("default").await.unwrap(), Outcome::Empty, "the delayed one waits");
    }

    static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

    #[derive(Serialize, Deserialize)]
    struct Step {
        name: String,
        fail: bool,
    }

    impl Job for Step {
        const NAME: &'static str = "step";
        async fn handle(self) -> JobResult {
            LOG.lock().unwrap().push(self.name.clone());
            if self.fail {
                return Err("step failed".into());
            }
            Ok(())
        }
        fn tries() -> u32 {
            1
        }
    }

    #[derive(Serialize, Deserialize)]
    struct Limited;

    impl Job for Limited {
        const NAME: &'static str = "limited";
        async fn handle(self) -> JobResult {
            Ok(())
        }
        fn rate_limit() -> Option<(i64, u64)> {
            Some((1, 3600))
        }
    }

    fn step(name: &str, fail: bool) -> Step {
        Step { name: name.into(), fail }
    }

    async fn drain(queue: &str) -> Vec<Outcome> {
        let mut out = Vec::new();
        loop {
            match work_once(queue).await.unwrap() {
                Outcome::Empty => return out,
                other => out.push(other),
            }
        }
    }

    #[tokio::test]
    async fn chains_batches_limits_and_fakes() {
        let _turn = SERIAL.lock().await;
        rustvel_core::config::set(rustvel_core::Config::from_sections([("queue", "driver = \"database\"")]));
        rustvel_db::connect("sqlite::memory:").await.unwrap();
        rustvel_db::migrate::run(&[Box::new(JobsTables)]).await.unwrap();
        register::<Step>();
        register::<Limited>();
        LOG.lock().unwrap().clear();

        Chain::new().then(step("a", false)).then(step("b", true)).then(step("c", false)).dispatch().await.unwrap();
        drain("default").await;
        assert_eq!(*LOG.lock().unwrap(), ["a", "b"], "a failure stops the chain");
        LOG.lock().unwrap().clear();

        let id = Batch::new("import")
            .add(step("x", false))
            .add(step("y", true))
            .add(step("z", false))
            .dispatch()
            .await
            .unwrap();
        assert_eq!(batch(id).await.unwrap().unwrap().pending, 3);
        drain("default").await;
        let status = batch(id).await.unwrap().unwrap();
        assert_eq!((status.total, status.pending, status.failed, status.finished), (3, 0, 1, true));
        assert_eq!(status.progress(), 100);

        Limited.dispatch().await.unwrap();
        Limited.dispatch().await.unwrap();
        let outcomes = drain("default").await;
        assert!(matches!(outcomes[..], [Outcome::Done(_), Outcome::Released(_)]), "{outcomes:?}");
        assert_eq!(size("default").await.unwrap(), 1, "the second waits for the next window");
        assert_eq!(clear("default").await.unwrap(), 1);

        fake();
        step("faked", false).dispatch().await.unwrap();
        assert_pushed::<Step>();
        assert_not_pushed::<Limited>();
        assert_eq!(pushed::<Step>()[0].name, "faked");
        *FAKE.lock().unwrap() = None;
    }

    /// Needs an SQS endpoint: `RUSTVEL_TEST_SQS_ENDPOINT=http://127.0.0.1:59000` (moto works).
    #[tokio::test]
    async fn sqs_driver() {
        let Ok(endpoint) = std::env::var("RUSTVEL_TEST_SQS_ENDPOINT") else { return };
        let _turn = SERIAL.lock().await;
        rustvel_core::config::set(rustvel_core::Config::from_sections([(
            "queue",
            format!("driver = \"sqs\"\nretry_after = 30\n[sqs]\nkey = \"test\"\nsecret = \"test\"\nregion = \"us-east-1\"\nprefix = \"{endpoint}/123456789012\"").as_str(),
        )]));
        rustvel_db::connect("sqlite::memory:").await.unwrap();
        rustvel_db::migrate::run(&[Box::new(JobsTables)]).await.unwrap();
        register::<Step>();
        let url = sqs_create_queue(&endpoint, "default").await.unwrap();
        assert!(url.ends_with("/default"), "{url}");
        // Whatever earlier runs left behind (SQS allows one purge a minute, so drain instead).
        while work_once("default").await.unwrap() != Outcome::Empty {}
        table("failed_jobs").delete().await.unwrap();

        step("from sqs \"quoted\" & <tagged>", false).dispatch().await.unwrap();
        assert!(matches!(work_once("default").await.unwrap(), Outcome::Done(_)));
        assert!(LOG.lock().unwrap().iter().any(|l| l == "from sqs \"quoted\" & <tagged>"));
        step("bad", true).dispatch().await.unwrap();
        assert!(matches!(work_once("default").await.unwrap(), Outcome::Failed(_)));
        assert_eq!(table("failed_jobs").count().await.unwrap(), 1);
        assert_eq!(work_once("default").await.unwrap(), Outcome::Empty);
    }

    /// A small beanstalkd: one tube, enough of the protocol for the driver.
    async fn fake_beanstalkd() -> u16 {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

        #[derive(Clone)]
        struct Item {
            id: u64,
            body: String,
            state: &'static str,
            reserves: i64,
        }
        static JOBS: Mutex<Vec<Item>> = Mutex::new(Vec::new());
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut socket = BufReader::new(socket);
                    loop {
                        let mut line = String::new();
                        if socket.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                        let parts: Vec<String> = line.split_whitespace().map(str::to_string).collect();
                        let reply = {
                            let arg = |i: usize| parts.get(i).cloned().unwrap_or_default();
                            match parts[0].as_str() {
                                "use" => format!("USING {}\r\n", arg(1)),
                                "watch" | "ignore" => "WATCHING 1\r\n".to_string(),
                                "put" => {
                                    let bytes: usize = arg(4).parse().unwrap();
                                    let mut data = vec![0; bytes + 2];
                                    socket.read_exact(&mut data).await.unwrap();
                                    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                                    let state = if arg(2) == "0" { "ready" } else { "delayed" };
                                    let body = String::from_utf8_lossy(&data[..bytes]).into_owned();
                                    JOBS.lock().unwrap().push(Item { id, body, state, reserves: 0 });
                                    format!("INSERTED {id}\r\n")
                                }
                                "reserve-with-timeout" => {
                                    let mut jobs = JOBS.lock().unwrap();
                                    match jobs.iter_mut().find(|j| j.state == "ready") {
                                        Some(job) => {
                                            job.state = "reserved";
                                            job.reserves += 1;
                                            format!("RESERVED {} {}\r\n{}\r\n", job.id, job.body.len(), job.body)
                                        }
                                        None => "TIMED_OUT\r\n".to_string(),
                                    }
                                }
                                "delete" => {
                                    JOBS.lock().unwrap().retain(|j| j.id.to_string() != arg(1));
                                    "DELETED\r\n".to_string()
                                }
                                "release" => {
                                    let mut jobs = JOBS.lock().unwrap();
                                    if let Some(job) = jobs.iter_mut().find(|j| j.id.to_string() == arg(1)) {
                                        // Delays are counted as passed at once, to keep the test quick.
                                        job.state = "ready";
                                    }
                                    "RELEASED\r\n".to_string()
                                }
                                "stats-job" => {
                                    let jobs = JOBS.lock().unwrap();
                                    let reserves =
                                        jobs.iter().find(|j| j.id.to_string() == arg(1)).map_or(0, |j| j.reserves);
                                    let yaml = format!("---\nid: {}\nreserves: {reserves}\n", arg(1));
                                    format!("OK {}\r\n{yaml}\r\n", yaml.len())
                                }
                                "stats-tube" => {
                                    let ready = JOBS.lock().unwrap().iter().filter(|j| j.state == "ready").count();
                                    let yaml = format!("---\nname: {}\ncurrent-jobs-ready: {ready}\n", arg(1));
                                    format!("OK {}\r\n{yaml}\r\n", yaml.len())
                                }
                                peek if peek.starts_with("peek-") => {
                                    let want = &peek[5..];
                                    let jobs = JOBS.lock().unwrap();
                                    match jobs.iter().find(|j| j.state == want) {
                                        Some(job) => format!("FOUND {} {}\r\n{}\r\n", job.id, job.body.len(), job.body),
                                        None => "NOT_FOUND\r\n".to_string(),
                                    }
                                }
                                _ => "UNKNOWN_COMMAND\r\n".to_string(),
                            }
                        };
                        socket.get_mut().write_all(reply.as_bytes()).await.unwrap();
                    }
                });
            }
        });
        port
    }

    #[derive(Serialize, Deserialize)]
    struct SecondTry;

    static SECOND_TRY_RUNS: AtomicU32 = AtomicU32::new(0);

    impl Job for SecondTry {
        const NAME: &'static str = "second_try";
        async fn handle(self) -> JobResult {
            if SECOND_TRY_RUNS.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err("first try fails".into());
            }
            Ok(())
        }
        fn tries() -> u32 {
            2
        }
    }

    #[tokio::test]
    async fn beanstalkd_driver() {
        let _turn = SERIAL.lock().await;
        let port = fake_beanstalkd().await;
        rustvel_core::config::set(rustvel_core::Config::from_sections([(
            "queue",
            format!("driver = \"beanstalkd\"\n[beanstalkd]\nhost = \"127.0.0.1\"\nport = {port}").as_str(),
        )]));
        rustvel_db::connect("sqlite::memory:").await.unwrap();
        rustvel_db::migrate::run(&[Box::new(JobsTables)]).await.unwrap();
        register::<Step>();
        register::<SecondTry>();

        step("over beanstalkd", false).dispatch().await.unwrap();
        SecondTry.dispatch().await.unwrap();
        step("broken", true).dispatch().await.unwrap();
        assert_eq!(size("default").await.unwrap(), 3);

        let outcomes = drain("default").await;
        let count = |f: fn(&Outcome) -> bool| outcomes.iter().filter(|o| f(o)).count();
        assert_eq!(count(|o| matches!(o, Outcome::Done(_))), 2, "{outcomes:?}");
        assert_eq!(count(|o| matches!(o, Outcome::Retrying(_))), 1, "the second-try job's first try");
        assert_eq!(count(|o| matches!(o, Outcome::Failed(_))), 1, "the broken one has one try");
        assert!(LOG.lock().unwrap().iter().any(|l| l == "over beanstalkd"));
        assert_eq!(table("failed_jobs").count().await.unwrap(), 1);

        step("later", false).dispatch_after(60).await.unwrap();
        assert_eq!(size("default").await.unwrap(), 0, "delayed jobs aren't ready");
        assert_eq!(clear("default").await.unwrap(), 1);
    }
}
