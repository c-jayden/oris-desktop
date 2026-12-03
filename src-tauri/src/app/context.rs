//! Application request identity, issued by the local owner adapter. Background
//! jobs do not inherit this context or a client's history grant.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;

#[derive(Clone)]
pub struct Session {
    id: Uuid,
    active: Arc<AtomicBool>,
    gui: bool,
}
impl Session {
    pub fn new(id: Uuid, active: Arc<AtomicBool>) -> Self {
        Self {
            id,
            active,
            gui: false,
        }
    }
    pub fn new_gui(id: Uuid, active: Arc<AtomicBool>) -> Self {
        Self {
            id,
            active,
            gui: true,
        }
    }
    pub fn id(&self) -> Uuid {
        self.id
    }
    pub fn is_gui(&self) -> bool {
        self.gui
    }
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }
    pub fn close(&self) {
        self.active.store(false, Ordering::SeqCst);
    }
}
#[derive(Clone)]
pub struct Expectation {
    pub kind: String,
    pub id: String,
    pub revision: u64,
}
#[derive(Clone)]
pub struct Call {
    pub session: Session,
    pub expected_settings_revision: Option<u64>,
    pub operation_id: Option<String>,
    pub expected_configuration: Option<Expectation>,
}
tokio::task_local! { pub static CALL: Call; }
pub fn session() -> Option<Session> {
    CALL.try_with(|call| call.session.clone()).ok()
}
pub fn active_session_id() -> Option<Uuid> {
    session()
        .filter(Session::is_active)
        .map(|session| session.id())
}
pub fn active_session_is_gui() -> bool {
    session().is_some_and(|session| session.is_active() && session.is_gui())
}
pub fn request_active() -> bool {
    session().is_none_or(|session| session.is_active())
}
pub fn expected_settings_revision() -> Option<u64> {
    CALL.try_with(|call| call.expected_settings_revision)
        .ok()
        .flatten()
}
pub fn operation_id() -> Option<String> {
    CALL.try_with(|call| call.operation_id.clone())
        .ok()
        .flatten()
}
pub fn expected_configuration(kind: &str, id: &str) -> Option<u64> {
    CALL.try_with(|call| {
        call.expected_configuration
            .as_ref()
            .filter(|expected| expected.kind == kind && expected.id == id)
            .map(|expected| expected.revision)
    })
    .ok()
    .flatten()
}
pub fn operation_call(operation_id: Option<String>) -> Option<Call> {
    CALL.try_with(|call| Call {
        operation_id,
        ..call.clone()
    })
    .ok()
}

/// Closing the adapter task also revokes in-flight application access, even if
/// the transport future is cancelled before its asynchronous cleanup can run.
pub struct SessionEnd(pub Session);
impl Drop for SessionEnd {
    fn drop(&mut self) {
        self.0.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn background_jobs_do_not_inherit_client_authority() {
        let session = Session::new(Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
        let end = SessionEnd(session.clone());
        CALL.scope(
            Call {
                session: session.clone(),
                expected_settings_revision: Some(3),
                operation_id: Some("fixture-operation".into()),
                expected_configuration: None,
            },
            async {
                assert!(active_session_id().is_some());
                assert!(tokio::spawn(async {
                    active_session_id().is_none() && operation_id().is_none()
                })
                .await
                .unwrap());
                drop(end);
                assert!(!request_active());
                assert!(active_session_id().is_none());
            },
        )
        .await;
    }
}
