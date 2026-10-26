// Loopback HTTP peers exercise transport failures without using an external provider.
use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
async fn response(
    headers: &'static str,
    delay_headers: bool,
) -> (Url, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = vec![0; 8192];
        let _ = stream.read(&mut request).await;
        if delay_headers {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = stream.write_all(headers.as_bytes()).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    });
    (
        Url::parse(&format!("http://{address}/fixture")).unwrap(),
        task,
    )
}
#[tokio::test]
async fn header_and_body_timeouts_are_retryable_without_exposing_provider_data() {
    for (headers, delay) in [
        ("HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\n", true),
        ("HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\n", false),
    ] {
        let (url, server) = response(headers, delay).await;
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(30))
            .build()
            .unwrap();
        let failure =
            request_json_detailed(client, url, "fixture-key", json!({"fixture":true}), 1024)
                .await
                .unwrap_err();
        server.abort();
        assert_eq!(failure.kind, FailureKind::Timeout);
        assert_eq!(failure.message, "Provider request timed out");
        assert!(!failure.message.contains("fixture-key"));
    }
}
#[tokio::test]
async fn http_authentication_and_throttle_metadata_do_not_include_response_bodies() {
    for (headers, kind, delay) in [
        (
            "HTTP/1.1 401 Unauthorized\r\nContent-Length: 16\r\n\r\nprivate-response",
            FailureKind::Authentication,
            None,
        ),
        (
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 120\r\nContent-Length: 0\r\n\r\n",
            FailureKind::RateLimited,
            Some(120),
        ),
    ] {
        let (url, server) = response(headers, false).await;
        let failure = request_json_detailed(
            Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(2))
                .build()
                .unwrap(),
            url,
            "fixture-key",
            json!({}),
            1024,
        )
        .await
        .unwrap_err();
        server.abort();
        assert_eq!(failure.kind, kind);
        assert_eq!(failure.retry_after_seconds, delay);
        assert!(!failure.message.contains("private-response"));
        assert!(!failure.message.contains("fixture-key"));
    }
}
