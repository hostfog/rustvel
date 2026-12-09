# Queue dashboard and inspector

```rust
App::new().web(routes::web).queue_dashboard().inspector()
```

New apps have both turned on. They open only in the `local` environment, unless a gate says who may see them:

```rust
gate::define("view-dashboards", |user, _| async move { user == Some(1) });
```

## Queue dashboard: `/rustvel/queues`

- jobs finished each minute over the last hour, and how many wait on each queue
- job batches with their progress
- failed jobs with their errors, to retry or delete

Queues shown are `queue.dashboard_queues` (`["default"]`). Throughput is counted in the cache, so workers on
several servers need a shared cache.

## Inspector: `/rustvel/inspector`

The last 500 requests, database queries, mail and jobs, kept in memory. Click a request to see the queries, mail
and jobs it caused; slow queries (over 100 ms) stand out. It's meant for development: leave it off in production.

Your own tools can listen to the same things:

```rust
rustvel::db::listen(|sql, bindings, ms| if ms > 500.0 { log::warn!("slow query: {sql}") });
rustvel::mail::listen(|message| log::info!("mail to {:?}", message.to));
rustvel::queue::listen(|queue, job, status| log::info!("{queue}: {} {status}", job["job"]));
```

## Metrics: `/rustvel/metrics`

```rust
App::new().web(routes::web).metrics()
```

Live numbers for the last hour: requests each minute, the average response time, server errors, queries, jobs,
CPU load and memory, the slowest requests and queries, and the busiest users. Thresholds:

```toml
# config/metrics.toml
slow_request_ms = 1000
slow_query_ms = 100
```

Numbers are kept in memory for each process.

## More on the queue dashboard and inspector

The queue dashboard also counts runs and errors for each job, lists the jobs waiting (database driver), and can
retry or delete every failed job at once. The inspector has an errors tab (5xx responses), shows each request's
query string, user and browser, and filters as you type.
