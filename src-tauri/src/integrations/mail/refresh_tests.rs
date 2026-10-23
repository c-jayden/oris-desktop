use super::*;
use std::net::TcpListener;

// Loopback sockets exercise shutdown ownership without an IMAP account.
#[test]
fn refresh_shuts_down_the_registered_socket_and_cleanup_is_scoped() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (_server, _) = listener.accept().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let sockets = Arc::new(Mutex::new(HashMap::new()));
    let epoch = Arc::new(AtomicU64::new(0));
    let first = IdleInterrupt::new("mail", sockets.clone(), epoch.clone(), 0);
    first.register(&client).unwrap();
    let second = IdleInterrupt::new("mail", sockets.clone(), epoch.clone(), 0);
    second.register(&client).unwrap();
    drop(first);
    assert_eq!(sockets.lock().unwrap().len(), 1);
    epoch.fetch_add(1, Ordering::SeqCst);
    for stream in sockets.lock().unwrap().values() {
        stream.shutdown(Shutdown::Both).unwrap();
    }
    let mut byte = [0_u8];
    assert!(!matches!(client.read(&mut byte), Ok(count) if count > 0));
    assert!(second.requested());
    drop(second);
    assert!(sockets.lock().unwrap().is_empty());
}

#[test]
fn refresh_before_registration_cannot_be_lost() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (_server, _) = listener.accept().unwrap();
    let sockets = Arc::new(Mutex::new(HashMap::new()));
    let epoch = Arc::new(AtomicU64::new(1));
    let interrupt = IdleInterrupt::new("mail", sockets.clone(), epoch, 0);
    assert!(interrupt.register(&client).is_err());
    assert!(sockets.lock().unwrap().is_empty());
}
