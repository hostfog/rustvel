//! Events and listeners.
//!
//! ```ignore
//! #[derive(Clone)]
//! pub struct UserRegistered { pub user_id: i64 }
//!
//! // at boot
//! event::listen(|e: UserRegistered| async move { send_welcome(e.user_id).await });
//!
//! // anywhere
//! event::dispatch(UserRegistered { user_id: user.id }).await;
//! ```
//!
//! Listeners run in the order they were added, one after another. A listener that fails is logged and the rest
//! still run.
//!
//! Slow work goes on the queue: `listen_queued` turns the event into a job, which a worker runs later.
//!
//! ```ignore
//! event::listen_queued(|e: OrderShipped| SendShipmentNotice { order_id: e.order_id });
//! ```
//!
//! A subscriber keeps a group of listeners together:
//!
//! ```ignore
//! pub struct UserEvents;
//!
//! impl Subscriber for UserEvents {
//!     fn subscribe() {
//!         event::listen(|e: Login| async move { /* ... */ });
//!         event::listen(|e: Logout| async move { /* ... */ });
//!     }
//! }
//!
//! event::subscribe::<UserEvents>();
//! ```

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};

use rustvel_queue::{Dispatch, Job};

type BoxFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;
type Listener = Arc<dyn Fn(&(dyn Any + Send + Sync)) -> BoxFuture + Send + Sync>;

static LISTENERS: RwLock<Option<HashMap<TypeId, Vec<Listener>>>> = RwLock::new(None);

/// What a listener may return: nothing, or a `Result` whose error is logged.
pub trait ListenerResult {
    fn into_result(self) -> Result<(), String>;
}

impl ListenerResult for () {
    fn into_result(self) -> Result<(), String> {
        Ok(())
    }
}

impl<E: std::fmt::Display> ListenerResult for Result<(), E> {
    fn into_result(self) -> Result<(), String> {
        self.map_err(|e| e.to_string())
    }
}

/// Adds a listener for events of type `E`.
pub fn listen<E, F, Fut>(listener: F)
where
    E: Clone + Send + Sync + 'static,
    F: Fn(E) -> Fut + Send + Sync + 'static,
    Fut: Future + Send + 'static,
    Fut::Output: ListenerResult,
{
    let wrapped: Listener = Arc::new(move |event: &(dyn Any + Send + Sync)| {
        let event = event.downcast_ref::<E>().expect("listener registered for this type").clone();
        let fut = listener(event);
        Box::pin(async move { fut.await.into_result() })
    });
    let mut all = LISTENERS.write().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_with(HashMap::new).entry(TypeId::of::<E>()).or_default().push(wrapped);
}

/// When `E` happens, the job `make` builds from it goes on the queue. The job type is registered for the worker.
pub fn listen_queued<E, J, F>(make: F)
where
    E: Clone + Send + Sync + 'static,
    J: Job,
    F: Fn(E) -> J + Send + Sync + 'static,
{
    rustvel_queue::register::<J>();
    listen(move |event: E| {
        let job = make(event);
        async move { job.dispatch().await.map_err(|e| e.to_string()) }
    });
}

/// A group of listeners, added together with [`subscribe`].
pub trait Subscriber {
    fn subscribe();
}

pub fn subscribe<S: Subscriber>() {
    S::subscribe();
}

type Recorded = Vec<(TypeId, Box<dyn Any + Send + Sync>)>;

static FAKE: Mutex<Option<Recorded>> = Mutex::new(None);

/// Runs every listener for this event. Returns how many ran.
pub async fn dispatch<E: Clone + Send + Sync + 'static>(event: E) -> usize {
    if let Some(recorded) = FAKE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        recorded.push((TypeId::of::<E>(), Box::new(event)));
        return 0;
    }
    let listeners: Vec<Listener> = LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|all| all.get(&TypeId::of::<E>()).cloned())
        .unwrap_or_default();
    for listener in &listeners {
        if let Err(err) = listener(&event).await {
            tracing::error!("listener for {} failed: {err}", std::any::type_name::<E>());
        }
    }
    listeners.len()
}

/// Whether anything listens for `E`.
pub fn has_listeners<E: 'static>() -> bool {
    LISTENERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|all| all.get(&TypeId::of::<E>()).is_some_and(|l| !l.is_empty()))
}

/// Removes every listener for `E`. For tests.
pub fn forget<E: 'static>() {
    if let Some(all) = LISTENERS.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        all.remove(&TypeId::of::<E>());
    }
}

/// From now on events are recorded instead of reaching their listeners. For tests.
pub fn fake() {
    *FAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Vec::new());
}

/// Listeners run again.
pub fn unfake() {
    *FAKE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Events of type `E` dispatched since [`fake`].
pub fn dispatched<E: Clone + 'static>() -> Vec<E> {
    FAKE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .flatten()
        .filter(|(id, _)| *id == TypeId::of::<E>())
        .filter_map(|(_, event)| event.downcast_ref::<E>().cloned())
        .collect()
}

#[track_caller]
pub fn assert_dispatched<E: Clone + 'static>() {
    assert!(!dispatched::<E>().is_empty(), "expected a {} event", std::any::type_name::<E>());
}

#[track_caller]
pub fn assert_not_dispatched<E: Clone + 'static>() {
    assert!(dispatched::<E>().is_empty(), "a {} event was dispatched", std::any::type_name::<E>());
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::*;

    #[derive(Clone)]
    struct Paid(i64);

    #[derive(Clone)]
    struct Unheard;

    static TOTAL: AtomicI64 = AtomicI64::new(0);

    #[tokio::test]
    async fn listeners_run_in_order_and_failures_dont_stop_the_rest() {
        listen(|e: Paid| async move {
            TOTAL.fetch_add(e.0, Ordering::SeqCst);
        });
        listen(|_: Paid| async { Err::<(), _>("mail server down") });
        listen(|e: Paid| async move {
            TOTAL.fetch_add(e.0 * 10, Ordering::SeqCst);
            Ok::<(), String>(())
        });
        assert_eq!(dispatch(Paid(2)).await, 3);
        assert_eq!(TOTAL.load(Ordering::SeqCst), 22);
        assert!(has_listeners::<Paid>());
        assert_eq!(dispatch(Unheard).await, 0);
        forget::<Paid>();
        assert!(!has_listeners::<Paid>());
    }

    #[derive(Clone)]
    struct Shipped(i64);

    static NOTICES: AtomicI64 = AtomicI64::new(0);

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Notice {
        order: i64,
    }

    impl Job for Notice {
        const NAME: &'static str = "notice";
        async fn handle(self) -> rustvel_queue::JobResult {
            NOTICES.fetch_add(self.order, Ordering::SeqCst);
            Ok(())
        }
    }

    struct Shipping;

    impl Subscriber for Shipping {
        fn subscribe() {
            listen_queued(|e: Shipped| Notice { order: e.0 });
        }
    }

    #[tokio::test]
    async fn queued_listeners_subscribers_and_fakes() {
        rustvel_core::config::set(rustvel_core::Config::from_sections([("queue", "driver = \"database\"")]));
        rustvel_db::connect("sqlite::memory:").await.unwrap();
        rustvel_db::migrate::run(&[Box::new(rustvel_queue::JobsTables)]).await.unwrap();
        subscribe::<Shipping>();
        dispatch(Shipped(7)).await;
        assert_eq!(rustvel_queue::size("default").await.unwrap(), 1, "the listener waits on the queue");
        rustvel_queue::work_once("default").await.unwrap();
        assert_eq!(NOTICES.load(Ordering::SeqCst), 7);

        fake();
        dispatch(Shipped(8)).await;
        assert_eq!(rustvel_queue::size("default").await.unwrap(), 0, "faked events reach no listener");
        assert_eq!(dispatched::<Shipped>()[0].0, 8);
        assert_not_dispatched::<Paid>();
        unfake();
    }
}
