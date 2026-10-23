//! Http provider operations.
use super::*;

pub(super) fn endpoint(base: &str, suffix: &str) -> Result<Url, String> {
    let mut url = Url::parse(base.trim()).map_err(|_| "Provider URL is invalid".to_string())?;
    let loopback = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
    );
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("Provider URL requires HTTPS, except for a local development server".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("Provider URL cannot contain credentials or a fragment".into());
    }
    let current = url.path().trim_end_matches('/');
    if !current.ends_with(suffix) {
        let prefix = if current.is_empty() { "/v1" } else { current };
        url.set_path(&format!("{prefix}/{suffix}"));
    }
    Ok(url)
}

pub(super) fn client() -> Result<Client, String> {
    static CLIENT: std::sync::OnceLock<Result<Client, String>> = std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .pool_idle_timeout(Duration::from_secs(90))
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(60))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|_| "Could not create provider connection".to_string())
        })
        .clone()
}

// Keep provider responses small; diagnostics contain no URL, credentials or body.
pub(super) async fn request_json(
    endpoint: Url,
    secret: &str,
    payload: Value,
    max_bytes: usize,
) -> Result<Value, String> {
    request_json_detailed(
        client()
            .map_err(SummaryFailure::from)
            .map_err(|e| e.message)?,
        endpoint,
        secret,
        payload,
        max_bytes,
    )
    .await
    .map_err(|error| error.message)
}
pub(super) async fn request_json_detailed(
    client: Client,
    endpoint: Url,
    secret: &str,
    payload: Value,
    max_bytes: usize,
) -> Result<Value, SummaryFailure> {
    let started = Instant::now();
    let request_bytes = serde_json::to_vec(&payload)
        .map_err(|_| {
            SummaryFailure::new(
                FailureKind::Configuration,
                "Could not encode provider request",
            )
        })?
        .len();
    let trace = SUMMARY_ATTEMPT
        .try_with(Clone::clone)
        .unwrap_or_else(|_| "unscoped".into());
    let stage = CONTENT_STAGE
        .try_with(Clone::clone)
        .unwrap_or_else(|_| "other".into());
    static REQUEST_NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let request = REQUEST_NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    log::info!(
        "PROVIDER_REQUEST_STARTED attempt={} request={} stage={} request_bytes={}",
        trace,
        request,
        stage,
        request_bytes
    );
    let transport = |error: reqwest::Error, phase: &str| {
        let kind = if error.is_timeout() {
            FailureKind::Timeout
        } else {
            FailureKind::Connection
        };
        let phase = if error.is_connect() { "connect" } else { phase };
        log::warn!("PROVIDER_REQUEST_FAILED attempt={} request={} stage={} phase={} category={} elapsed_ms={} request_bytes={}",trace,request,stage,phase,kind.name(),started.elapsed().as_millis(),request_bytes);
        SummaryFailure::new(
            kind,
            if error.is_timeout() {
                "Provider request timed out"
            } else {
                "Could not connect to provider; check its URL and network connection"
            },
        )
    };
    let mut response = client
        .post(endpoint)
        .bearer_auth(secret)
        .json(&payload)
        .send()
        .await
        .map_err(|error| transport(error, "response_headers"))?;
    let headers_ms = started.elapsed().as_millis();
    log::info!(
        "PROVIDER_HEADERS_RECEIVED attempt={} request={} stage={} elapsed_ms={}",
        trace,
        request,
        stage,
        headers_ms
    );
    let body_started = Instant::now();
    let status = response.status().as_u16();
    if !response.status().is_success() {
        let kind = match status {
            401 | 403 => FailureKind::Authentication,
            400 | 413 | 422 => FailureKind::InvalidResponse,
            429 => FailureKind::RateLimited,
            408 | 425 | 500..=599 => FailureKind::Unavailable,
            _ => FailureKind::Configuration,
        };
        log::warn!("PROVIDER_REQUEST_FAILED attempt={} phase=http_status category={} status={} elapsed_ms={} request_bytes={}",trace,kind.name(),status,started.elapsed().as_millis(),request_bytes);
        let mut failure = SummaryFailure::new(kind, format!("Provider returned HTTP {status}"));
        failure.retry_after_seconds = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok());
        return Err(failure);
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes as u64)
    {
        return Err(SummaryFailure::new(
            FailureKind::InvalidResponse,
            "Provider response exceeded the size limit",
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| transport(error, "response_body"))?
    {
        if body.len() + chunk.len() > max_bytes {
            return Err(SummaryFailure::new(
                FailureKind::InvalidResponse,
                "Provider response exceeded the size limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    log::info!(
        "PROVIDER_REQUEST_COMPLETED attempt={} elapsed_ms={} request_bytes={} response_bytes={}",
        trace,
        started.elapsed().as_millis(),
        request_bytes,
        body.len()
    );
    log::info!("PROVIDER_PHASE_TIMING attempt={} request={} stage={} wait_headers_ms={} read_body_ms={} response_bytes={}",trace,request,stage,headers_ms,body_started.elapsed().as_millis(),body.len());
    let parse_started = Instant::now();
    let parsed = serde_json::from_slice(&body).map_err(|_| {
        SummaryFailure::new(
            FailureKind::InvalidResponse,
            "Provider returned invalid JSON",
        )
    });
    log::info!(
        "PROVIDER_JSON_PARSED attempt={} request={} stage={} elapsed_ms={} valid={}",
        trace,
        request,
        stage,
        parse_started.elapsed().as_millis(),
        parsed.is_ok()
    );
    parsed
}

// Ask MiniMax for complete audio bytes. Playback happens later in speech.rs.
