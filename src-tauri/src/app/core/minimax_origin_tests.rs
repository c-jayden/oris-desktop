use super::Core;
use crate::app::actions::{self, App};
use axum::{extract::OriginalUri, http::HeaderMap, routing::post, Json, Router};
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::{net::TcpListener, task::JoinHandle};

async fn gateway() -> (String, Arc<Mutex<Vec<String>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let handler = move |headers: HeaderMap, OriginalUri(uri): OriginalUri| {
        let captured = captured.clone();
        async move {
            captured
                .lock()
                .unwrap()
                .push(headers["authorization"].to_str().unwrap().into());
            if uri.path().ends_with("/get_voice") {
                return Json(json!({"base_resp":{"status_code":0},"system_voice":[]}));
            }
            // Three silent MPEG-1 Layer III frames; the real probe validates the audio container.
            let mut frame = vec![0; 417];
            frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x64]);
            Json(
                json!({"base_resp":{"status_code":0},"data":{"status":2,"audio":hex::encode(frame.repeat(3))}}),
            )
        }
    };
    let app = Router::new().fallback(post(handler));
    (
        url,
        requests,
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }),
    )
}

#[tokio::test]
async fn switching_minimax_gateways_never_sends_a_previous_sites_key() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let (a, requests_a, server_a) = gateway().await;
    let (b, requests_b, server_b) = gateway().await;
    let app = || App::new(&core);

    core.update_settings(json!({"speech":{"base_url":format!("{a}/v1/t2a_v2")}}))
        .await
        .unwrap();
    actions::save_secret_for_origin(app(), "minimax".into(), "fixture-a".into(), Some(a.clone()))
        .await
        .unwrap();
    core.test_connection("minimax", None).await.unwrap();

    core.update_settings(json!({"speech":{"base_url": format!("{b}/v1/t2a_v2")}}))
        .await
        .unwrap();
    assert!(core.test_connection("minimax", None).await.is_err());
    assert!(actions::get_available_voices(app(), Some(true))
        .await
        .is_err());
    assert!(core.snapshot_speech_auth().await.is_err());
    assert!(requests_b.lock().unwrap().is_empty());

    actions::save_secret_for_origin(app(), "minimax".into(), "fixture-b".into(), Some(b.clone()))
        .await
        .unwrap();
    core.test_connection("minimax", None).await.unwrap();
    actions::get_available_voices(app(), Some(true))
        .await
        .unwrap();
    assert_eq!(
        *requests_b.lock().unwrap(),
        ["Bearer fixture-b", "Bearer fixture-b"]
    );

    core.update_settings(json!({"speech":{"base_url": format!("{a}/another/t2a_v2")}}))
        .await
        .unwrap();
    core.test_connection("minimax", None).await.unwrap();
    assert_eq!(
        *requests_a.lock().unwrap(),
        ["Bearer fixture-a", "Bearer fixture-a"]
    );
    server_a.abort();
    server_b.abort();
}
