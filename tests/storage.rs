//! Explicitly opt-in. The runner scopes credentials and cleans the same fresh prefix.
use aws_credential_types::Credentials;
use itb::{
    Cancel,
    storage::{self, Action, Config, Get, List, Policy, Put},
};
use std::{env, fs, time::Duration};
#[tokio::test]
#[ignore = "requires tests/silo.py with an isolated bucket"]
async fn isolated_store() {
    let var = |name| env::var(name).unwrap();
    let bucket = var("ITB_S3_BUCKET");
    let prefix = var("TEST_PREFIX");
    assert!(
        bucket
            .strip_prefix("itb-rust-test-")
            .is_some_and(|s| s.len() == 10 && s.bytes().all(|c| c.is_ascii_hexdigit()))
    );
    assert_eq!(prefix.len(), 25);
    assert!(
        prefix
            .strip_suffix('/')
            .is_some_and(|s| s.bytes().all(|c| c.is_ascii_hexdigit()))
    );
    let cfg = Config {
        endpoint: var("ITB_S3_ENDPOINT"),
        bucket,
        region: var("ITB_S3_REGION"),
        path_style: true,
        max_attempts: 2,
        proxy: None,
        ca: None,
        credentials: Credentials::new(
            var("ITB_S3_ACCESS_KEY_ID"),
            var("ITB_S3_SECRET_ACCESS_KEY"),
            None,
            None,
            "test",
        ),
        connect_timeout: Duration::from_secs(5),
        header_timeout: Duration::from_secs(5),
        operation_timeout: Duration::from_secs(15),
    };
    let stop = Cancel::new(false);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    fs::write(&file, "Rust S3 test").unwrap();
    let key = format!("{prefix}domain");
    let put = Action::Put(Put {
        file: file.clone(),
        verify: true,
        metadata: vec!["Purpose=fixture".into()],
        ..Put::default()
    });
    let get = |sha256| {
        Action::Get(Get {
            output: dir.path().join("out"),
            policy: Policy::Replace,
            verify: true,
            sha256,
            ..Get::default()
        })
    };
    let list = Action::List(List {
        all: true,
        limit: 0,
        page_size: 1,
        token: None,
    });
    assert_eq!(
        storage::run(&cfg, &prefix, &list, &stop).await.unwrap()["count"],
        0
    );
    let (a, b) = tokio::join!(
        storage::run(&cfg, &key, &put, &stop),
        storage::run(&cfg, &key, &put, &stop)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let (success, failure) = if a.is_ok() { (a, b) } else { (b, a) };
    assert_eq!(failure.unwrap_err().code, "E_TARGET_CONFLICT");
    let sha = success.unwrap()["sha256"].as_str().unwrap().to_owned();
    let meta = storage::run(&cfg, &key, &Action::Stat, &stop)
        .await
        .unwrap();
    assert_eq!(meta["metadata"]["purpose"], "fixture");
    assert_eq!(
        storage::run(&cfg, &prefix, &list, &stop).await.unwrap()["count"],
        1
    );
    assert_eq!(
        storage::run(&cfg, &key, &get(Some(sha)), &stop)
            .await
            .unwrap()["size"],
        12
    );
    assert_eq!(
        storage::run(&cfg, &key, &get(Some("0".repeat(64))), &stop)
            .await
            .unwrap_err()
            .code,
        "E_CHECKSUM_MISMATCH"
    );
    assert_eq!(
        fs::read(dir.path().join("out")).unwrap(),
        fs::read(file).unwrap()
    );
    let reuse = Action::Put(Put {
        file: dir.path().join("out"),
        policy: Policy::Verify,
        ..Put::default()
    });
    assert_eq!(
        storage::run(&cfg, &key, &reuse, &stop).await.unwrap()["status"],
        "reused"
    );
    storage::run(&cfg, &key, &Action::Remove, &stop)
        .await
        .unwrap();
    assert_eq!(
        storage::run(&cfg, &prefix, &list, &stop).await.unwrap()["count"],
        0
    );
}
