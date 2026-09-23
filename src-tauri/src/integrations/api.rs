// Local HTTP API for other apps. Each source has its own token and jobs.
use crate::{
    app::core::Core,
    domain::model::{Incoming, Source},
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
}
fn failure(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error":message.into()}))).into_response()
}
async fn request_timeout(request: Request, next: Next) -> Response {
    // Bound the complete request, including authentication and JSON body reads,
    // so a slow sender cannot indefinitely hold permission-triggered shutdown.
    match tokio::time::timeout(Duration::from_secs(15), next.run(request)).await {
        Ok(response) => response,
        Err(_) => failure(StatusCode::REQUEST_TIMEOUT, "Request timed out"),
    }
}
// Check the app state and source token before allowing a request to reach a handler.
async fn authorize(State(state): State<ApiState>, mut request: Request, next: Next) -> Response {
    if !state.core.runtime.lock().await.permissions_ready {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "Required permissions are not ready",
        );
    }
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
    // Permission state may change while authentication or rate limiting awaits.
    if !state.core.runtime.lock().await.permissions_ready {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "Required permissions are not ready",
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
    // A request body may finish arriving after its connection was authorized.
    if !state.core.runtime.lock().await.permissions_ready {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "Required permissions are not ready",
        );
    }
    let key = match idempotency(&headers) {
        Ok(k) => k,
        Err(e) => return failure(StatusCode::BAD_REQUEST, e),
    };
    match state.core.ingest(source, input, kind, key).await {
        Ok(job) => (
            StatusCode::ACCEPTED,
            Json(json!({"job_id":job.id,"status":job.status})),
        )
            .into_response(),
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
async fn speak(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    headers: HeaderMap,
    Json(input): Json<Incoming>,
) -> Response {
    ingest(state, source, headers, input, "speak").await
}
async fn job(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    Path(id): Path<String>,
) -> Response {
    match state.core.db.job(&id).await{Ok(j)if j.source_id==source.id=>Json(json!({"job_id":j.id,"status":j.status,"wait_reason":j.wait_reason,"error":j.error,"handled":j.handled,"created_at":j.created_at,"updated_at":j.updated_at})).into_response(),_=>failure(StatusCode::NOT_FOUND,"Job not found")}
}
async fn cancel(
    State(state): State<ApiState>,
    Extension(source): Extension<Source>,
    Path(id): Path<String>,
) -> Response {
    match state.core.db.job(&id).await {
        Ok(j) if j.source_id == source.id => {
            match state.core.job_action(id, "cancel".into(), false).await {
                Ok(()) => Json(json!({"status":"cancelled"})).into_response(),
                Err(e) => failure(StatusCode::CONFLICT, e),
            }
        }
        _ => failure(StatusCode::NOT_FOUND, "Job not found"),
    }
}
async fn health(State(state): State<ApiState>) -> Json<Value> {
    Json(
        json!({"status":"ok","service":"oris-desktop","version":env!("CARGO_PKG_VERSION"),"paused":state.core.settings.read().await.paused}),
    )
}
// Register the public paths and the checks applied to every request.
fn router(core: Arc<Core>) -> Router {
    let state = ApiState {
        core,
        rates: Arc::new(Mutex::new(HashMap::new())),
    };
    Router::new()
        .route("/v1/events", post(events))
        .route("/v1/speak", post(speak))
        .route("/v1/jobs/{id}", get(job))
        .route("/v1/jobs/{id}/cancel", post(cancel))
        .route("/v1/health", get(health))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .layer(middleware::from_fn(request_timeout))
        .with_state(state)
}

// Start or stop the listener as permissions and server settings change.
pub async fn supervise(core: Arc<Core>) {
    loop {
        let conf = core.settings.read().await.server.clone();
        let permissions_ready = core.runtime.lock().await.permissions_ready;
        if !conf.enabled || !permissions_ready {
            core.runtime.lock().await.api_running = false;
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        let addr = format!("{}:{}", conf.host, conf.port);
        let listener = match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => l,
            Err(e) => {
                let mut rt = core.runtime.lock().await;
                rt.api_running = false;
                rt.api_error = Some(format!("无法监听 {addr}：{e}"));
                drop(rt);
                core.changed();
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        {
            let mut rt = core.runtime.lock().await;
            // Binding is asynchronous, so check readiness once more before
            // publishing this listener as active or serving any requests.
            if !rt.permissions_ready {
                rt.api_running = false;
                drop(rt);
                drop(listener);
                continue;
            }
            rt.api_running = true;
            rt.api_error = None;
        }
        core.changed();
        let observe = core.clone();
        let desired = conf.clone();
        let shutdown = async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let current = observe.settings.read().await.server.clone();
                let permissions_ready = observe.runtime.lock().await.permissions_ready;
                if !permissions_ready
                    || !current.enabled
                    || current.host != desired.host
                    || current.port != desired.port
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
    #[test]
    fn idempotency_header_is_bounded() {
        let mut h = HeaderMap::new();
        h.insert("idempotency-key", "sample".parse().unwrap());
        assert_eq!(idempotency(&h).unwrap(), Some("sample".into()));
        h.insert("idempotency-key", "".parse().unwrap());
        assert!(idempotency(&h).is_err());
    }
}
