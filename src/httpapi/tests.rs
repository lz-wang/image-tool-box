use super::*;
use tokio::sync::mpsc::unbounded_channel;

#[tokio::test]
async fn timed_out_workers_still_own_both_directories_and_slots() {
    let slots = Arc::new(Semaphore::new(2));
    let (began, mut started) = unbounded_channel();
    let (ended, mut finished) = unbounded_channel();
    let mut release = vec![];
    let mut requests = vec![];
    for _ in 0..2 {
        let session = Session {
            dir: tempfile::tempdir().unwrap(),
            _permit: slots.clone().try_acquire_owned().unwrap(),
        };
        let (send, wait) = std::sync::mpsc::channel();
        release.push(send);
        let began = began.clone();
        let ended = ended.clone();
        requests.push(tokio::spawn(async move {
            let task = job(session, move |dir, flag| {
                began.send(dir.path().to_owned()).unwrap();
                // Simulate an uninterruptible codec call with a deterministic release point.
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
                ended.send(flag.load(Ordering::Relaxed)).unwrap();
                Ok(Output::Json(Value::Null))
            });
            time::timeout(Duration::from_millis(150), task).await
        }));
    }
    let a = started.recv().await.unwrap();
    let b = started.recv().await.unwrap();
    assert_ne!(a, b);
    for req in requests {
        assert!(req.await.unwrap().is_err())
    }
    assert!(a.is_dir() && b.is_dir());
    assert!(slots.clone().try_acquire_owned().is_err());
    for send in release {
        send.send(()).unwrap();
    }
    for _ in 0..2 {
        assert!(finished.recv().await.unwrap())
    }
    let _permits = time::timeout(Duration::from_secs(2), slots.acquire_many(2))
        .await
        .unwrap()
        .unwrap();
    assert!(!a.exists() && !b.exists());
}

#[tokio::test]
async fn body_drop_releases_private_download() {
    let slots = Arc::new(Semaphore::new(1));
    let session = Session {
        dir: tempfile::tempdir().unwrap(),
        _permit: slots.clone().try_acquire_owned().unwrap(),
    };
    let dir = session.dir.path().to_owned();
    let path = dir.join("example.png");
    std::fs::write(&path, [0; 128]).unwrap();
    let resp = Output::Download {
        file: std::fs::File::open(path).unwrap(),
        name: "test.png".into(),
        mime: "image/png",
        input_bytes: 10,
        operation: "resize",
        symbology: None,
    }
    .respond(session)
    .unwrap();
    assert_eq!(slots.available_permits(), 0);
    assert!(dir.is_dir());
    drop(resp);
    assert_eq!(slots.available_permits(), 1);
    assert!(!dir.exists());
}
