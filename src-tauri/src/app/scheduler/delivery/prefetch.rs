//! Lookahead TTS synthesis for the next chunk with in-flight request deduplication.
use super::super::*;

struct InflightGuard {
    core: Arc<Core>,
    key: String,
    tx: Option<crate::app::core::SpeechPrefetchTx>,
}

impl InflightGuard {
    fn finish(mut self, result: Result<Vec<u8>, String>) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(result));
        }
        self.remove();
    }

    fn remove(&self) {
        let mut map = self
            .core
            .speech_inflight
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.remove(&self.key);
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(Err("prefetch_cancelled".into())));
        }
        self.remove();
    }
}

pub(super) fn inflight_key(job_id: &str, part_key: &str) -> String {
    format!("{job_id}:{part_key}")
}

pub(super) fn take_inflight_receiver(
    core: &Arc<Core>,
    job_id: &str,
    part_key: &str,
) -> Option<crate::app::core::SpeechPrefetchRx> {
    let key = inflight_key(job_id, part_key);
    let map = core
        .speech_inflight
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.get(&key).cloned()
}

pub(super) async fn wait_inflight_receiver(
    mut rx: crate::app::core::SpeechPrefetchRx,
) -> Option<Vec<u8>> {
    loop {
        if let Some(result) = rx.borrow().clone() {
            return result.ok();
        }
        if rx.changed().await.is_err() {
            return None;
        }
    }
}

/// If a background lookahead synthesis is already running for this chunk, await its result
/// instead of triggering a duplicate paid TTS request.
#[cfg(test)]
pub(super) async fn await_inflight_prefetch(
    core: &Arc<Core>,
    job_id: &str,
    part_key: &str,
) -> Option<Vec<u8>> {
    let rx = take_inflight_receiver(core, job_id, part_key)?;
    wait_inflight_receiver(rx).await
}

pub(super) fn spawn_next_part_prefetch(
    core: &Arc<Core>,
    settings: Settings,
    expected_account_fp: String,
    job_id: String,
    generation: u64,
    next_part: crate::domain::content::SpeechPart,
) {
    let key = inflight_key(&job_id, &next_part.key);
    let tx = {
        let mut map = core
            .speech_inflight
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if map.contains_key(&key) {
            return;
        }
        let (tx, rx) = tokio::sync::watch::channel(None);
        map.insert(key.clone(), rx);
        tx
    };
    let guard = InflightGuard {
        core: core.clone(),
        key,
        tx: Some(tx),
    };
    let prefetch_core = core.clone();
    core.spawn_background(async move {
        if prefetch_core.is_stopping() {
            drop(guard);
            return;
        }
        if let Ok(Some(cached)) = prefetch_core.db.speech_audio(&job_id, &next_part.key).await {
            guard.finish(Ok(cached));
            return;
        }
        {
            let rt = prefetch_core.runtime.lock().await;
            if rt.generation != generation
                || rt.muted
                || rt.tts_billing_blocked.is_some()
                || rt.playback.job_id.as_deref() != Some(&job_id)
            {
                drop(guard);
                return;
            }
        }
        let Ok(speech_auth) = prefetch_core.snapshot_speech_auth().await else {
            drop(guard);
            return;
        };
        if speech_auth.settings.output_language != settings.output_language
            || speech_auth.account_fingerprint != expected_account_fp
        {
            drop(guard);
            return;
        }
        match services::synthesize_with_auth(
            &speech_auth,
            &speech_auth.settings.output_language,
            &next_part.text,
        )
        .await
        {
            Ok(audio) => {
                // Cache regardless of whether playback already moved on to this chunk;
                // part.key already hashes speech config, text, language, and credential.
                let _ = prefetch_core
                    .db
                    .cache_speech_audio(&job_id, &next_part.key, audio.clone())
                    .await;
                guard.finish(Ok(audio));
            }
            Err(error) => {
                guard.finish(Err(error.message));
            }
        }
    });
}
