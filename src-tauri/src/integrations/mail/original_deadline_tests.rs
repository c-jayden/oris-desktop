use super::*;
#[tokio::test]
async fn deadline_interrupts_only_the_manual_read_and_releases_its_limiter() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        std::thread::sleep(Duration::from_millis(200));
    });
    let slots = Arc::new(tokio::sync::Semaphore::new(1));
    let permit = Arc::new(slots.clone().acquire_owned().await.unwrap());
    let result = original_worker(permit, Duration::from_millis(30), move |interrupt| {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        interrupt.register(&stream).unwrap();
        let mut byte = [0; 1];
        let _ = stream.read(&mut byte);
        Err("Fixture read ended".into())
    })
    .await
    .unwrap_err();
    assert!(result.contains("超时"));
    let _reacquired = tokio::time::timeout(Duration::from_secs(1), slots.clone().acquire_owned())
        .await
        .unwrap()
        .unwrap();
    server.join().unwrap();
}
