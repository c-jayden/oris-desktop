# Settings refinement acceptance — 2026-10-16

## Complete scope checklist

- [x] Query the configured MiniMax account's system, cloned and generated voices; select by exact `voice_id`, with readable names. Remove the manual custom-ID entry without discarding saved IDs or account-created voices.
- [x] Keep output device, voice and API Key on the main voice page. Serialize automatic saves as narrow patches; commit keys on blur/Enter, never each character. Empty input does not delete a key. Failures stay visible and block testing until resolved or explicitly discarded.
- [x] Move request URL, model, speed, pitch, volume and pronunciation dictionary to the right drawer. Drafts are separate, cancel does not save, and explicit commits exclude the main-page voice ID. Use `测试声音配置`; do not test dirty or unconfirmed state.
- [x] Edit pronunciation as word/pronunciation pairs. Preserve existing entries and pronunciation-side slashes, support add/remove, validate nonempty pairs, 100-entry and 512-byte limits.
- [x] Have an independent `gpt-6-astra` / `ultra` subagent review descriptions for all six settings menus; implement and re-review its substantive findings.
- [x] Have a second independent `gpt-6-astra` / `ultra` subagent review permission layout. Summarize granted items compactly; keep unknown, denied, restricted and unavailable items as full rows. Input monitoring uses `已授权` only when its existing authorization state is true.
- [x] Hide the entire credential-configuration block and concrete configuration/log paths. Keep both existing directory buttons. Do not delete files, credentials or underlying functionality.
- [x] Offer retention presets 1, 3, 7, 14, 30, 180 days and unlimited. Preserve legacy non-preset values until the user changes them. Zero means no automatic pruning, not an immediate cutoff.
- [x] Filter SMS by directly related topic/purpose, not substring or a synonym table. Use automatically saved removable tags, neutral examples, failure reporting, configuration checks and existing code/privacy boundaries.
- [x] Leave automation business logic untouched. Do not package, install, push, generate paid audio, play speech, query real SMS or change user credentials during acceptance.

## Voice discovery and persistence

Verified the official [MiniMax voice-list contract](https://platform.minimax.cn/docs/api-reference/voice-management-get): POST `get_voice`, bearer authentication and `voice_type=all`. The backend derives the sibling operation from the saved speech endpoint, preserving the configured region, custom proxy prefix and query. It does not replace the saved domain with the documentation example. Keys remain behind the existing backend secret interface. Requests retain existing HTTPS/loopback validation, redirect refusal, timeouts and bounded-response handling.

System, cloning and generation records are mapped separately, deduplicated by exact ID and safely rendered as text. An unknown saved voice remains a compatibility option. Missing credentials, loading, empty results, service failure and absence of the selected voice are distinct states; discovery never selects a replacement automatically. Official documentation notes that cloned/generated voices must first be used successfully before appearing; ORIS does not synthesize audio to activate them.

Main-page writes run sequentially and update only the changed field. Later choices cannot be overwritten by earlier responses. Failed drafts remain visible with retry/discard; tests are disabled while saving or when changes are unconfirmed. Discarding an unconfirmed key change also reloads account voices. The drawer sends only its six parameter fields and cannot overwrite a concurrently selected voice.

Configuration testing still invokes synthesis but does not play audio. Its cost/no-play consequence remains visible. Audition remains an explicit collapsed secondary action; no test or audition was invoked against a real provider during this work.

## SMS semantic exclusion

The existing `exclude_keywords` storage key is retained for compatibility, but its values are now topics. Body substring matches no longer decide exclusion, including in the final database ingestion path. Only an exact supplied sender identifier or literal signature can be excluded before classification; no institution identity is inferred.

The existing classification request includes the topics and asks for an explicit exclusion decision based on the central subject or purpose. Incidental mentions, negations and broad associations do not qualify. An exclusion must name an exact configured topic and quote nonempty evidence from the actual body. Missing/malformed decisions fail closed when topics are configured. Exclusion is evaluated before OTP display or speech.

Synthetic cases include `活动推广` with a promotional message that never contains that phrase, a settings-confirmation message that contains the phrase but is retained, unrelated delivery content, invalid evidence and provider failure. No personal financial-message material is used in the new filter UI, screenshots or test examples.

The durable claim remains before classification. A final complete source-config check prevents late responses from producing effects after configuration changes. Failed classification creates no speech/code effect and is not automatically replayed; the cumulative failure count is described accurately. Topic saves use a dedicated partial backend operation under the SMS policy lock, preserving enabled state and other configuration. Tag operations are serialized, failures retain the desired tags, and the source toggle is disabled until saves are confirmed.

## Copy and permission review

The copy subagent covered General, Voice, Presence, Quiet Rules, AI Summary, and Access & Data plus their referenced components. It corrected the distinction between passive identity verification and unlocking, disclosed actual synthesis-test behavior, included SMS in permission/AI-use explanations, removed storage and implementation chatter, and kept meaningful privacy, failure and destructive-action consequences. Final follow-up verified the four remaining wording fixes: empty-topic meaning, audition lifecycle status, cumulative SMS failures, and unconfirmed audio-device discovery.

The separate permission subagent verified platform filtering, complementary granted/actionable groups, preview exclusion, refresh/failure behavior, and unchanged permission predicates. Refresh announcements were placed outside the busy container. Neither review agent accessed real accounts or modified files.

## Verification

- Full frontend regression: **183 tests passed across 41 files**.
- Backend synthetic regression: **164 tests passed** using the signed runner and `isolated-release`.
- TypeScript, ESLint and `git diff --check`: passed.
- Local HTTP test verifies the list endpoint, bearer header and exact list-only payload without a real key or provider.
- Tests cover voice categories/empty/malformed/business errors, selection preservation, stale results, automatic-save ordering, secret failure/blank preservation, drawer cancel/failure/save, dictionary validation, privacy-path hiding with intact directory actions, retention compatibility/unlimited semantics, permission states, SMS semantic contracts/OTP precedence/de-duplication/config changes and tag-save ordering/failures.
- Browser acceptance used isolated synthetic fixtures at **1100 × 760** and **820 × 600**. All six settings pages had equal client/scroll widths at the narrow size; necessary vertical scrolling remained. The 560 px drawer stayed within the 820 px viewport with a visible footer and scrollable body. Reduced motion used a 1 ms opacity lifecycle and Escape closed correctly.
- Actual browser interactions verified cloned-voice selection, narrow automatic-save payloads, dictionary validation and save, cancellation without a write, list failure preserving selection, compact all-granted and mixed permissions, retention options, SMS tag add/remove/failure/retry. No console errors were observed.
- Design detector warnings were limited to pre-existing sidebar and underline layout transitions. No dependency was added. Temporary browser fixtures were removed.

## Limits

This validates the implementation, protocol handling, synthetic decision contracts and rendered interactions. It does **not** claim a successful query against the user's real MiniMax account, measured live-model semantic-filter accuracy, live mail/SMS integration, native Windows runtime acceptance or TTS listening acceptance. All browser account data and SMS examples were synthetic. Model-based topic decisions can still make mistakes; broad associations are prohibited by policy, but code cannot prove the model's semantic judgment from a quoted substring alone.

No new DMG was built. Existing installation, previously delivered packages, real account credentials and message retention data were not changed.

## Screenshots

- [Voice main page](verification-2026-10-16-settings/voice-main.png)
- [Voice parameter drawer](verification-2026-10-16-settings/voice-drawer.png)
- [Compact granted permissions](verification-2026-10-16-settings/privacy-granted.png)
- [Neutral SMS topic tags](verification-2026-10-16-settings/sms-topics.png)
