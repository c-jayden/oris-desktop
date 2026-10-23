//! GUI focus is a short-lived verification hint, never physical presence proof.
use crate::app::context::Session;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

const LIFETIME: Duration = Duration::from_secs(15);
#[derive(Clone)]
struct Gui {
    expires: Instant,
    visible: bool,
    focused: bool,
    minimized: bool,
}
#[derive(Clone)]
struct Preview {
    owner: Session,
    session: String,
    expires: Instant,
    key: String,
    stream: Option<Uuid>,
}
#[derive(Default)]
pub struct Leases {
    gui: Mutex<HashMap<Uuid, Gui>>,
    preview: Mutex<Option<Preview>>,
}

impl Leases {
    pub fn heartbeat(&self, owner: Uuid, visible: bool, focused: bool, minimized: bool) {
        self.gui
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                owner,
                Gui {
                    expires: Instant::now() + LIFETIME,
                    visible,
                    focused,
                    minimized,
                },
            );
    }
    pub fn focused(&self) -> bool {
        let now = Instant::now();
        self.gui
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values()
            .any(|gui| gui.expires > now && gui.visible && !gui.minimized && gui.focused)
    }
    fn visible(&self, owner: Uuid, now: Instant) -> bool {
        self.gui
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&owner)
            .is_some_and(|gui| gui.expires > now && gui.visible && !gui.minimized)
    }
    pub fn can_preview(&self, owner: Uuid) -> bool {
        self.visible(owner, Instant::now())
            && self
                .preview
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .is_none()
    }
    pub fn set_preview(&self, owner: Session, session: String) -> Option<String> {
        if !owner.is_active() || !self.visible(owner.id(), Instant::now()) {
            return None;
        }
        let mut preview = self
            .preview
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if preview.is_some() {
            return None;
        }
        let key = crate::storage::db::new_token();
        *preview = Some(Preview {
            owner,
            session,
            expires: Instant::now() + LIFETIME,
            key: key.clone(),
            stream: None,
        });
        Some(key)
    }
    pub fn renew_preview(&self, owner: Uuid, session: &str) -> bool {
        let now = Instant::now();
        if !self.visible(owner, now) {
            return false;
        }
        let mut preview = self
            .preview
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(preview) = preview.as_mut().filter(|preview| {
            preview.owner.id() == owner && preview.session == session && preview.expires > now
        }) {
            preview.expires = now + LIFETIME;
            true
        } else {
            false
        }
    }
    /// The capability stays in the native GUI bridge and binds exactly one
    /// secondary transport. Its authority remains the original live session.
    pub fn stream_owner(&self, stream: Uuid, session: &str, key: &str) -> Option<Session> {
        let now = Instant::now();
        let gui = self.gui.lock().unwrap_or_else(|error| error.into_inner());
        let mut preview = self
            .preview
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let preview = preview.as_mut()?;
        if !preview.owner.is_active()
            || preview.expires <= now
            || preview.session != session
            || preview.key != key
            || !gui
                .get(&preview.owner.id())
                .is_some_and(|gui| gui.expires > now && gui.visible && !gui.minimized)
            || preview.stream.is_some_and(|owner| owner != stream)
        {
            return None;
        }
        preview.stream = Some(stream);
        preview.expires = now + LIFETIME;
        Some(preview.owner.clone())
    }
    pub fn release_stream(&self, stream: Uuid) -> Option<String> {
        let mut preview = self
            .preview
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if preview
            .as_ref()
            .is_some_and(|preview| preview.stream == Some(stream))
        {
            preview.take().map(|preview| preview.session)
        } else {
            None
        }
    }
    pub fn release_preview(&self, owner: Uuid) -> Option<String> {
        let mut preview = self
            .preview
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if preview
            .as_ref()
            .is_some_and(|preview| preview.owner.id() == owner)
        {
            preview.take().map(|preview| preview.session)
        } else {
            None
        }
    }
    pub fn disconnect(&self, owner: Uuid) -> Option<String> {
        self.gui
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&owner);
        self.release_preview(owner)
            .or_else(|| self.release_stream(owner))
    }
    pub fn expire(&self, now: Instant) -> (Vec<Uuid>, Option<String>) {
        let mut gui = self.gui.lock().unwrap_or_else(|error| error.into_inner());
        let owners: Vec<_> = gui
            .iter()
            .filter(|(_, value)| value.expires <= now)
            .map(|(owner, _)| *owner)
            .collect();
        for owner in &owners {
            gui.remove(owner);
        }
        let mut preview = self
            .preview
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let expired = preview.as_ref().is_some_and(|preview| {
            preview.expires <= now
                || !preview.owner.is_active()
                || !gui
                    .get(&preview.owner.id())
                    .is_some_and(|gui| gui.visible && !gui.minimized && gui.expires > now)
        });
        (
            owners,
            if expired {
                preview.take().map(|preview| preview.session)
            } else {
                None
            },
        )
    }
    pub fn revoke_preview(&self) -> Option<String> {
        self.preview
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .map(|preview| preview.session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leases_expire_and_one_connection_cannot_take_another_preview() {
        let leases = Leases::default();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        assert!(!leases.can_preview(first));
        leases.heartbeat(first, true, true, false);
        leases.heartbeat(second, true, false, false);
        assert!(leases.focused());
        assert!(leases
            .set_preview(
                Session::new(
                    first,
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true))
                ),
                "fixture-preview".into()
            )
            .is_some());
        assert!(!leases.can_preview(second));
        assert!(!leases.renew_preview(second, "fixture-preview"));
        assert!(leases.release_preview(second).is_none());
        assert!(leases.renew_preview(first, "fixture-preview"));
        leases.heartbeat(first, false, false, false);
        assert!(!leases.focused());
        assert_eq!(
            leases.expire(Instant::now()).1.as_deref(),
            Some("fixture-preview")
        );
        let (owners, _) = leases.expire(Instant::now() + Duration::from_secs(16));
        assert_eq!(owners.len(), 2);
        assert!(!leases.focused());
    }
}
