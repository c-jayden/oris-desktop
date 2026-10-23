//! A secondary response path delegates only preview frames. It cannot inherit
//! general history access, and every frame checks the live original authority.
use super::leases::Leases;
use crate::app::context::Session;
use serde_json::Value;
use std::{future::Future, time::Duration};
pub type Failure = (&'static str, &'static str);
const DENIED: Failure = (
    "preview_unavailable",
    "Preview authority expired, changed or belongs to another connection",
);

pub async fn frame<C, CF, F, FF>(
    leases: &Leases,
    stream: uuid::Uuid,
    session: &str,
    key: &str,
    check: C,
    capture: F,
) -> Result<Value, Failure>
where
    C: Fn(Session) -> CF,
    CF: Future<Output = Result<u64, Failure>>,
    F: FnOnce() -> FF,
    FF: Future<Output = Result<Value, Failure>>,
{
    let owner = leases.stream_owner(stream, session, key).ok_or(DENIED)?;
    let version = check(owner.clone()).await?;
    let frame = tokio::time::timeout(Duration::from_secs(2), capture())
        .await
        .map_err(|_| {
            (
                "preview_unavailable",
                "Preview capture exceeded its deadline",
            )
        })??;
    let current = leases
        .stream_owner(stream, session, key)
        .filter(|current| current.id() == owner.id())
        .ok_or(DENIED)?;
    if check(current).await? != version {
        return Err(DENIED);
    }
    // Native adapters already keep only their latest small JPEG. A preview never
    // occupies chunk assembly or the primary control response writer.
    if serde_json::to_vec(&frame).map_err(|_| DENIED)?.len() > super::protocol::MAX_FRAME - 128 {
        return Err((
            "preview_unavailable",
            "Preview frame exceeds its transport limit",
        ));
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    };
    fn fixture() -> (Leases, Session, String, uuid::Uuid) {
        let leases = Leases::default();
        let owner = Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
        leases.heartbeat(owner.id(), true, true, false);
        let key = leases
            .set_preview(owner.clone(), "fixture-preview".into())
            .unwrap();
        (leases, owner, key, uuid::Uuid::new_v4())
    }
    #[tokio::test]
    async fn the_secondary_connection_is_exclusive_and_hidden_or_closed_owners_revoke_it() {
        let (leases, owner, key, stream) = fixture();
        let other = uuid::Uuid::new_v4();
        assert!(leases
            .stream_owner(stream, "fixture-preview", "wrong-capability")
            .is_none());
        assert_eq!(
            leases
                .stream_owner(stream, "fixture-preview", &key)
                .unwrap()
                .id(),
            owner.id()
        );
        assert!(leases
            .stream_owner(other, "fixture-preview", &key)
            .is_none());
        assert!(leases.release_stream(other).is_none());
        leases.heartbeat(owner.id(), false, false, false);
        assert!(leases
            .stream_owner(stream, "fixture-preview", &key)
            .is_none());
        leases.heartbeat(owner.id(), true, true, false);
        owner.close();
        assert!(leases
            .stream_owner(stream, "fixture-preview", &key)
            .is_none());
        let (leases, _owner, key, stream) = fixture();
        assert!(leases
            .stream_owner(stream, "fixture-preview", &key)
            .is_some());
        assert_eq!(
            leases.disconnect(stream).as_deref(),
            Some("fixture-preview")
        );
        assert!(leases
            .stream_owner(stream, "fixture-preview", &key)
            .is_none());
    }
    #[tokio::test]
    async fn permission_epoch_changes_during_capture_discard_the_frame() {
        let (leases, _owner, key, stream) = fixture();
        let epoch = Arc::new(AtomicU64::new(1));
        let captured = epoch.clone();
        let result = frame(
            &leases,
            stream,
            "fixture-preview",
            &key,
            |_| {
                let epoch = epoch.clone();
                async move { Ok(epoch.load(Ordering::SeqCst)) }
            },
            || async move {
                captured.store(2, Ordering::SeqCst);
                Ok(serde_json::json!({"image":"private-frame"}))
            },
        )
        .await;
        assert!(result.is_err());
    }
    #[tokio::test]
    async fn expiry_and_window_hiding_during_capture_discard_data() {
        let (leases, owner, key, stream) = fixture();
        let result = frame(
            &leases,
            stream,
            "fixture-preview",
            &key,
            |_| async { Ok(1) },
            || async {
                leases.heartbeat(owner.id(), false, false, false);
                Ok(serde_json::json!({"image":"private-frame"}))
            },
        )
        .await;
        assert!(result.is_err());
        let (leases, _owner, key, stream) = fixture();
        leases.expire(std::time::Instant::now() + Duration::from_secs(16));
        assert!(frame(
            &leases,
            stream,
            "fixture-preview",
            &key,
            |_| async { Ok(1) },
            || async { Ok(Value::Null) }
        )
        .await
        .is_err());
    }
}
