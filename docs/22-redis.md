# Redis

Rustvel can keep the cache, sessions, queues and broadcasting in Redis, so several servers (or processes) share them.

`config/redis.toml`:

```toml
url = "${REDIS_URL:redis://127.0.0.1:6379}"     # redis://:password@host:6379/0, rediss:// for TLS
prefix = "blog:"                                # so apps can share one server
```

Then pick Redis where you want it:

| Setting | |
|---|---|
| `cache.store = "redis"` | the cache, rate limits and locks |
| `session.driver = "redis"` | sessions, expiring after `session.lifetime` |
| `queue.driver = "redis"` | queued jobs (failed jobs still go to the `failed_jobs` table) |
| `broadcasting.driver = "redis"` | broadcasts reach sockets on every server |

All four share one connection, which reconnects by itself.

## Using Redis directly

```rust
use rustvel::redis::AsyncCommands;

let mut redis = rustvel::redis::connection().await?;
let _: () = redis.set_ex("greeting", "hello", 60).await?;
let greeting: Option<String> = redis.get("greeting").await?;
```

## Queues on Redis

Jobs wait in a list per queue. A worker moves the job it takes into a "reserved" set until it's done, so if the worker dies the job is tried again after `queue.retry_after` seconds. Delayed jobs wait in a sorted set until they're due. Run as many workers as you like: each job goes to one.
