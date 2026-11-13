// Local HTTP API for other apps. Each source has its own token and jobs.
use crate::{
    app::core::Core,
    domain::model::{Incoming, Job, Source},
};
use axum::{
    extract::{ConnectInfo, DefaultBodyLimit, Extension, Path, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone)]
struct ApiState {
    core: Arc<Core>,
    rates: Arc<Mutex<HashMap<String, VecDeque<Instant>>>>,
    slots: Arc<tokio::sync::Semaphore>,
}
fn failure(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error":message.into()}))).into_response()
}
async fn request_timeout(State(state): State<ApiState>, request: Request, next: Next) -> Response {
    // Bound the complete request, including authentication and JSON body reads,
    // so a slow sender cannot indefinitely hold listener shutdown.
    if state.core.is_stopping() {
        return failure(StatusCode::SERVICE_UNAVAILABLE, "Service is stopping");
    }
    let Ok(permit) = state.slots.clone().try_acquire_owned() else {
        return failure(StatusCode::TOO_MANY_REQUESTS, "Request capacity reached");
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    // Axum owns its socket tasks. Track the complete business request separately
    // so stopping the listener also cancels in-flight body reads/actions before
    // the Service's final database barrier.
    state.core.spawn_background(async move {
        let _permit = permit;
        let response = match tokio::time::timeout(Duration::from_secs(15), next.run(request)).await
        {
            Ok(response) => response,
            Err(_) => failure(StatusCode::REQUEST_TIMEOUT, "Request timed out"),
        };
        let _ = sender.send(response);
    });
    receiver
        .await
        .unwrap_or_else(|_| failure(StatusCode::SERVICE_UNAVAILABLE, "Service is stopping"))
}
// Check the app state and source token before allowing a request to reach a handler.
async fn authorize(State(state): State<ApiState>, mut request: Request, next: Next) -> Response {
    // Browser-origin requests are not an implicit local API grant.
    if request.headers().contains_key("origin") {
        return failure(
            StatusCode::FORBIDDEN,
            "Browser-origin requests are not enabled",
        );
    }
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|p| p.0.ip().to_string())
        .unwrap_or_else(|| "local".into());
    if !allow(&state, format!("ip:{peer}"), 180).await {
        return failure(StatusCode::TOO_MANY_REQUESTS, "Request limit exceeded");
    }
    let token = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let source = match token {
        Some(token) if token.len() <= 256 => match state.core.db.authenticate(token).await {
            Ok(Some(s)) if s.enabled && s.kind == "webhook" => s,
            _ => return failure(StatusCode::UNAUTHORIZED, "Invalid or disabled source token"),
        },
        _ => return failure(StatusCode::UNAUTHORIZED, "Bearer token required"),
    };
    if !allow(&state, format!("source:{}", source.id), 120).await {
        return failure(
            StatusCode::TOO_MANY_REQUESTS,
            "Source request limit exceeded",
        );
    }

    request.extensions_mut().insert(source);
    next.run(request).await
}
// Limit requests in a recent time window for each caller or source.
async fn allow(state: &ApiState, key: String, limit: usize) -> bool {
    let now = Instant::now();
    let mut map = state.rates.lock().await;
    if map.len() > 4096 {
        map.retain(|_, v| {
            v.back()
                .is_some_and(|t| now.duration_since(*t) < Duration::from_secs(60))
        });
        if map.len() > 4096 && !map.contains_key(&key) {
            return false;
        }
    }
    let q = map.entry(key).or_default();
    while q
        .front()
        .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(60))
    {
        q.pop_front();
    }
    if q.len() >= limit {
        return false;
    }
    q.push_back(now);
    true
}
// Read the optional retry key so repeated requests can return the same job.
fn idempotency(headers: &HeaderMap) -> Result<Option<String>, String> {
    match headers.get("idempotency-key") {
        Some(v) => {
            let text = v.to_str().map_err(|_| "Invalid Idempotency-Key")?;
            if text.is_empty() || text.len() > 200 {
                return Err("Idempotency-Key must contain 1 to 200 bytes".into());
            }
            Ok(Some(text.into()))
        }
        None => Ok(None),
    }
}
// Return a job ID after saving the request; this does not mean audio has played.
async fn ingest(
    state: ApiState,
    source: Source,
    headers: HeaderMap,
    input: Incoming,
    kind: &str,
) -> Response {
    let key = match idempotency(&headers) {
        Ok(k) => k,
        Err(e) => return failure(StatusCode::BAD_REQUEST, e),
    };
    let source_id = source.id.clone();
    match state.core.ingest(source, input, kind, key).await {
        Ok(job) => {
            let _ = state
                .core
                .db
                .set_meta(
                    &format!("source_last_received:{source_id}"),
                    &crate::domain::model::now_ms().to_string(),
                )
                .await;
            state.core.changed();
            (
                StatusCode::ACCEPTED,
                Json(json!({"job_id":job.id,"status":job.status})),
            )
                .into_response()
        }
        Err(e) => {
            let code = if e.starts_with("IDEMPOTENCY_CONFLICT:") {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            failure(code, e)
        }
    }
}
async fn events(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    headers: HeaderMap,
    Json(input): Json<Incoming>,
) -> Response {
    ingest(state, source, headers, input, "event").await
}
async fn reminder_batch(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    Json(batch): Json<crate::domain::reminders::Batch>,
) -> Response {
    match state
        .core
        .db
        .create_reminder_batch(source.id, batch, crate::domain::model::now_ms())
        .await
    {
        Ok(plans) => {
            state.core.changed();
            (StatusCode::CREATED, Json(json!({"plans":plans}))).into_response()
        }
        Err(error) => failure(
            if error.starts_with("IDEMPOTENCY_CONFLICT") {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            },
            error,
        ),
    }
}
async fn reminder_plans(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
) -> Response {
    match state.core.db.reminder_plans(Some(source.id)).await {
        Ok(plans) => Json(json!({"plans":plans})).into_response(),
        Err(error) => failure(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}
async fn reminder_action(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let action = body["action"].as_str().unwrap_or("").to_owned();
    match state
        .core
        .db
        .reminder_plan_action(id, action, Some(source.id), crate::domain::model::now_ms())
        .await
    {
        Ok(plan) => {
            state.core.changed();
            Json(json!(plan)).into_response()
        }
        Err(error) => failure(StatusCode::BAD_REQUEST, error),
    }
}

async fn speak(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    headers: HeaderMap,
    Json(input): Json<Incoming>,
) -> Response {
    ingest(state, source, headers, input, "speak").await
}
fn job_status(job: &Job) -> Value {
    json!({"job_id":job.id,"status":job.status,"wait_reason":job.wait_reason,"error":job.error,"handled":job.handled,"created_at":job.created_at,"updated_at":job.updated_at,"expires_at":job.expires_at,"playback_completed":job.playback_history.successes>0,"completed_at":job.playback_history.last_success,"playback_history":job.playback_history})
}
async fn job(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    Path(id): Path<String>,
) -> Response {
    match state.core.db.job(&id).await {
        Ok(j) if j.source_id == source.id => Json(job_status(&j)).into_response(),
        _ => failure(StatusCode::NOT_FOUND, "Job not found"),
    }
}
async fn cancel(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    Path(id): Path<String>,
) -> Response {
    match state.core.db.job(&id).await {
        Ok(j) if j.source_id == source.id => {
            match state
                .core
                .job_action(id.clone(), "cancel".into(), false)
                .await
            {
                Ok(()) => match state.core.db.job(&id).await {
                    Ok(current) if current.source_id == source.id => {
                        let mut status = job_status(&current);
                        status["cancelled"] = json!(current.status == "cancelled");
                        Json(status).into_response()
                    }
                    _ => failure(StatusCode::NOT_FOUND, "Job not found"),
                },
                Err(e) => failure(StatusCode::CONFLICT, e),
            }
        }
        _ => failure(StatusCode::NOT_FOUND, "Job not found"),
    }
}
async fn health(State(state): State<ApiState>) -> Json<Value> {
    let muted = state.core.runtime.lock().await.muted;
    Json(
        json!({"status":"ok","service":"oris-desktop","version":env!("CARGO_PKG_VERSION"),"paused":muted,"muted":muted}),
    )
}
// Register the public paths and the checks applied to every request.
fn router(core: Arc<Core>) -> Router {
    let state = ApiState {
        core,
        rates: Arc::new(Mutex::new(HashMap::new())),
        slots: Arc::new(tokio::sync::Semaphore::new(64)),
    };
    Router::new()
        .route("/v1/events", post(events))
        .route("/v1/speak", post(speak))
        .route("/v1/reminders/batch", post(reminder_batch))
        .route("/v1/reminders", get(reminder_plans))
        .route("/v1/reminders/{id}/action", post(reminder_action))
        .route("/v1/jobs/{id}", get(job))
        .route("/v1/jobs/{id}/cancel", post(cancel))
        .route("/v1/health", get(health))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            request_timeout,
        ))
        .with_state(state)
}

// Start or stop the listener only when its own server settings change.
async fn bind_listener(host: &str, port: u16) -> std::io::Result<tokio::net::TcpListener> {
    tokio::net::TcpListener::bind((host, port)).await
}

pub async fn supervise(core: Arc<Core>) {
    loop {
        let conf = core.settings.read().await.server.clone();

        if !conf.enabled {
            {
                let mut rt = core.runtime.lock().await;
                rt.api_running = false;
                rt.api_bound = None;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        let addr = format!("{}:{}", conf.host, conf.port);
        let listener = match bind_listener(&conf.host, conf.port).await {
            Ok(l) => l,
            Err(e) => {
                let mut rt = core.runtime.lock().await;
                rt.api_running = false;
                rt.api_bound = None;
                rt.api_error = Some(format!("无法监听 {addr}：{e}"));
                drop(rt);
                core.changed();
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        {
            let mut rt = core.runtime.lock().await;
            rt.api_running = true;
            rt.api_bound = Some(conf.clone());
            rt.api_error = None;
        }
        core.changed();
        let observe = core.clone();
        let desired = conf.clone();
        let shutdown = async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let current = observe.settings.read().await.server.clone();

                if !current.enabled || current.host != desired.host || current.port != desired.port
                {
                    observe.runtime.lock().await.api_running = false;
                    observe.changed();
                    break;
                }
            }
        };
        let result = axum::serve(
            listener,
            router(core.clone()).into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown)
        .await;
        let mut rt = core.runtime.lock().await;
        rt.api_running = false;
        rt.api_bound = None;
        if let Err(e) = result {
            rt.api_error = Some(e.to_string());
        }
        drop(rt);
        core.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn listener_binding_reports_conflicts_and_rebinds_after_the_old_listener_closes() {
        let old = bind_listener("127.0.0.1", 0).await.unwrap();
        let address = old.local_addr().unwrap();
        assert!(bind_listener("127.0.0.1", address.port()).await.is_err());
        let connection = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut accepted, _) = old.accept().await.unwrap();
        drop(connection);
        use tokio::io::AsyncReadExt;
        assert_eq!(accepted.read(&mut [0u8; 1]).await.unwrap(), 0);
        drop(accepted);
        drop(old);
        let next = bind_listener("127.0.0.1", address.port()).await.unwrap();
        assert_eq!(next.local_addr().unwrap().port(), address.port());
    }
    #[test]
    fn idempotency_header_is_bounded() {
        let mut h = HeaderMap::new();
        h.insert("idempotency-key", "sample".parse().unwrap());
        assert_eq!(idempotency(&h).unwrap(), Some("sample".into()));
        h.insert("idempotency-key", "".parse().unwrap());
        assert!(idempotency(&h).is_err());
    }
}
