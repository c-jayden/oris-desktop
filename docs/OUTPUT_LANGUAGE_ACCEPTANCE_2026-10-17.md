# Output language and concise automatic speech

Historical milestone for commit `b6e132d`. The subsequent full-interface extension is documented in [Application language acceptance](I18N_ACCEPTANCE_2026-10-17.md).

## Behavior

- One persisted `output_language` setting accepts `zh` or `en`. Existing JSON/TOML settings default to Chinese. This controls generated summaries and spoken prose, not UI localization.
- Voice discovery still requests described system voices only. Existing deterministic language rules retain Chinese dialects and every supported English accent. The saved language filters the choices; changing language never replaces the saved voice ID.
- Single-message instructions ask for 1–3 short sentences, deduplicate equivalent language versions, and preserve supported requests, explicit deadlines and conditional consequences. Single content summaries are limited to 180 Chinese / 500 English characters; oversized results fail instead of being truncated. Batch summaries retain event coverage and have a 1,200-character ceiling.
- Sender names are attributed as supplied signatures. Original evidence and exact deadline text stay separate from spoken presentation.
- Ordinary received events wait for AI when source summarization is disabled or unavailable. External batches no longer fall back to automatic raw-body narration. Explicit `/speak` and “play original” remain exact-text actions.
- Same-language live-mail analyses can supply a single-message summary. Mixed briefings still summarize retained originals.
- Pending generated events are regenerated after a language change. Fixed-language notices, historical reviews, and derived replays retain their text and visibly wait for a matching language. A new review in the current language is a separate explicit operation.
- Review runs retain their own language. A separate cache keyed by mail identity and language leaves canonical classification, evidence, receipt identity and OTP deduplication unchanged. Cache validity includes the canonical analysis and retained body/header. Localization uses an independent prose-only request with no header-only downgrade.
- Old review scope receipts remain usable after migration. Known legacy Chinese review/notice renderers receive provenance; raw events are not relabeled. Overlong queued reviews are held until explicitly compacted; completed historical speech is retained.
- Language and content are checked before playback, including a model/synthesis result that returns after a setting change. Derived replays keep their generated-language provenance. Disabling source AI also revokes active work and excludes that source from return briefings.
- Localization rejects explicit verification-code values if a model repeats them, while retaining ordinary order identifiers. Original evidence is unchanged.

## Synthetic verification checklist

- [x] Old settings defaults, English TOML round trip, unsupported language rejection.
- [x] Chinese/English prompt contract, concise output budgets, source attribution and historical rendering.
- [x] Disabled-source long bilingual input stays retained and does not enter return briefings or accept a late summary.
- [x] External batch failure, incomplete coverage, interruption and disabled-source paths preserve originals without queued raw speech.
- [x] Independent Chinese/English review caches, canonical identity preservation, body-change invalidation and history cleanup.
- [x] Old scope migration and existing overlong queued-review recovery.
- [x] Manual grants cannot bypass language gates; derived replay provenance and language switching are covered.
- [x] Mixed business/OTP output is rejected without suppressing an order number.
- [x] UI language saves use narrow serialized patches; save failure retains the draft for retry.
- [x] Browser-rendered settings: English selection, incompatible saved voice guidance, English-only options including an Indian accent, English default audition, edited audition draft preserved across language changes.

Browser evidence: [English voice filtering](verification-2026-10-17-language/english-voice-filter.png).

## Scope of evidence

All new acceptance data is synthetic and uses temporary databases or mocked browser services. The original screenshot informed the failure-path diagnosis; its private contents were not copied into fixtures. No actual mailbox was read for these checks, no real mail was sent to a model, and no TTS generation or playback was performed. Prompt tests and bounded synthetic outputs do not establish the quality of a particular live model; that still requires a user-authorized provider acceptance run. No app installation, DMG, push, or changes to live credentials/configuration were performed.

## Final validation

- Rust library suite with the isolated-release feature and signed test runner: **174 passed**, 0 failed.
- Frontend suite: **195 passed** across 42 files.
- TypeScript typecheck, ESLint, and `git diff --check`: passed.
- Astra Ultra performed the requested read-only root-cause and follow-up reviews. Reported source-policy, language race, cache provenance, replay migration, output-budget and OTP issues were addressed and covered by synthetic regressions.
- The temporary browser harness and its development server were removed/stopped after verification. The committed screenshot contains synthetic content only.
