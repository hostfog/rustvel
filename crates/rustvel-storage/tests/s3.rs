//! Runs only with `RUSTVEL_TEST_S3_ENDPOINT` set to an S3-compatible server, such as MinIO or moto
//! (`http://127.0.0.1:9000`), which takes any key.

use rustvel_storage::{Disk, S3};

#[tokio::test]
async fn s3_disk() {
    let Ok(endpoint) = std::env::var("RUSTVEL_TEST_S3_ENDPOINT") else { return };
    let s3 = S3 {
        key: "test".into(),
        secret: "test-secret".into(),
        region: "us-east-1".into(),
        bucket: format!("rustvel-{}", std::process::id()),
        endpoint: Some(endpoint),
        url: None,
        path_style: true,
    };
    s3.create_bucket().await.unwrap();
    let disk = Disk::S3(s3);

    disk.put("avatars/1 two.png", b"png bytes").await.unwrap();
    disk.put("avatars/2.png", b"x").await.unwrap();
    disk.put("other.txt", b"y").await.unwrap();
    assert_eq!(disk.get("avatars/1 two.png").await.unwrap(), b"png bytes");
    assert_eq!(disk.size("avatars/1 two.png").await.unwrap(), 9);
    assert_eq!(disk.files("avatars").await.unwrap(), ["avatars/1 two.png", "avatars/2.png"]);
    assert_eq!(disk.files("").await.unwrap(), ["other.txt"]);
    assert!(disk.url("avatars/2.png").unwrap().ends_with("/avatars/2.png"));
    assert!(disk.temporary_url("avatars/2.png", 60).unwrap().contains("X-Amz-Signature="));
    disk.delete("avatars/2.png").await.unwrap();
    assert!(!disk.exists("avatars/2.png").await);
    assert!(disk.get("nope.txt").await.is_err());
}
