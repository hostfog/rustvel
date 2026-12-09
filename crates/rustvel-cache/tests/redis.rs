//! Runs only with `RUSTVEL_TEST_REDIS_URL` set, such as `redis://127.0.0.1:6379/15`.

#[tokio::test]
async fn redis_store() {
    let Ok(url) = std::env::var("RUSTVEL_TEST_REDIS_URL") else { return };
    rustvel_core::config::set(rustvel_core::Config::from_sections([
        ("cache", "store = \"redis\"\nprefix = \"t:\""),
        ("redis", &format!("url = \"{url}\"")),
    ]));
    rustvel_cache::flush().await;

    rustvel_cache::put("a", vec![1, 2], 60).await;
    assert_eq!(rustvel_cache::get::<Vec<i32>>("a").await, Some(vec![1, 2]));
    assert!(!rustvel_cache::add("a", 3, 60).await);
    assert!(rustvel_cache::add("b", 3, 60).await);
    assert_eq!(rustvel_cache::increment("n", 2).await, 2);
    assert_eq!(rustvel_cache::hit("h", 60).await, 1);
    assert_eq!(rustvel_cache::hit("h", 60).await, 2);
    let lock = rustvel_cache::lock("job", 10).await.unwrap();
    assert!(rustvel_cache::lock("job", 10).await.is_none());
    lock.release().await;
    assert!(rustvel_cache::forget("a").await);
    rustvel_cache::flush().await;
    assert!(!rustvel_cache::has("b").await);
}
