//! Lookahead TTS synthesis for the next chunk while the current chunk is playing.
use super::super::*;

pub(super) fn spawn_next_part_prefetch(
    core: &Arc<Core>,
    settings: Settings,
    job_id: String,
    generation: u64,
    next_part: crate::domain::content::SpeechPart,
) {
    let prefetch_core = core.clone();
    core.spawn_background(async move {
        if prefetch_core.is_stopping() {
            return;
        }
        if prefetch_core
            .db
            .speech_audio(&job_id, &next_part.key)
            .await
            .ok()
            .flatten()
            .is_some()
        {
            return;
        }
        {
            let rt = prefetch_core.runtime.lock().await;
            if rt.generation != generation
                || rt.muted
                || rt.tts_billing_blocked.is_some()
                || rt.playback.job_id.as_deref() != Some(&job_id)
            {
                return;
            }
        }
        if let Ok(audio) =
            services::synthesize_for_settings(&settings, &settings.output_language, &next_part.text)
                .await
        {
            let still_same = prefetch_core.runtime.lock().await.generation == generation;
            if still_same {
                let _ = prefetch_core
                    .db
                    .cache_speech_audio(&job_id, &next_part.key, audio)
                    .await;
            }
        }
    });
}
