# ORIS Desktop — Release, Distribution & Extensibility Guide

This guide consolidates:
1. **Adding a custom TTS provider** via the pluggable Strategy + Registry architecture.
2. **macOS Developer ID signing & Apple notarization** for public release.
3. **Windows native acceptance** prerequisites before public release.

---

## 1. Extending ORIS with a Custom TTS Provider (3 Steps)

ORIS separates TTS synthesis into a backend **Strategy + Registry** (`src-tauri/src/integrations/services/speech/`) and a frontend **Provider Descriptor Registry** (`src/components/oris/tts-providers/registry.tsx`). Adding a new TTS vendor (e.g., ElevenLabs, Aliyun CosyVoice, Volcengine, Edge/Azure, or a self-hosted Kokoro/Fish server) requires **zero changes to playback or delivery dispatch**:

> Tip: If your target provider already exposes an OpenAI-compatible `POST /v1/audio/speech` endpoint (e.g. Kokoro-FastAPI, Fish Speech, CosyVoice gateway, One-API/New-API), you do **not** need any code changes — just select **OpenAI Compatible TTS** in Settings and enter its `Base URL` and `Model`.

### Step 1 — Implement `TtsProvider` in Rust

Create `src-tauri/src/integrations/services/speech/<your_provider>.rs`:

```rust
use super::provider::{SpeechError, SpeechFuture, TtsProvider};
use crate::domain::model::Settings;

pub struct MyTtsProvider;

impl TtsProvider for MyTtsProvider {
    fn id(&self) -> &'static str {
        "my_tts"
    }

    fn display_name(&self) -> &'static str {
        "My TTS"
    }

    fn synthesize<'a>(
        &'a self,
        settings: &'a Settings,
        language: &'a str,
        text: &'a str,
    ) -> SpeechFuture<'a> {
        Box::pin(async move {
            // 1. Read API key via crate::storage::secrets::get_secret("tts_my_tts")
            // 2. Call provider HTTP API and return raw MP3 audio bytes
            // 3. Return SpeechError::billing(...) on quota/balance exhaustion so
            //    ORIS automatically falls back to non-activating floating captions.
            let _ = (settings, language, text);
            Err(SpeechError::transient("not implemented"))
        })
    }
}
```

### Step 2 — Register the provider in `TtsRegistry`

1. Declare `mod my_tts;` in `src-tauri/src/integrations/services/speech/mod.rs`.
2. Add `registry.register(Box::new(MyTtsProvider));` inside `TtsRegistry::with_builtin_providers()` in `src-tauri/src/integrations/services/speech/registry.rs`.
3. Add any provider-specific settings struct to `SpeechSettings` (`src-tauri/src/domain/model/speech.rs`), credential slot mapping in `SpeechSettings::active_credential()`, and secret whitelist entry in `src-tauri/src/storage/secrets.rs` (if storing a dedicated key).

### Step 3 — Register the Settings UI panel in React

1. Create `src/components/oris/tts-providers/my-tts-panel.tsx`.
2. Append a `TtsProviderDescriptor` entry to `TTS_PROVIDERS` in `src/components/oris/tts-providers/registry.tsx` and add `"my_tts"` to `SpeechProvider` in `src/lib/api-types.ts`.
3. Add English translations for any new UI labels in `src/locales/en.json` and verify with `pnpm audit:i18n`.

---

## 2. macOS Public Distribution Checklist (Developer ID + Notarization)

For local development, `scripts/release-mac.mjs` signs with an Apple Development certificate. Public distribution (direct download / GitHub Releases / Gumroad / Lemon Squeezy) requires **Developer ID Application** signing + **Apple Notarization**:

### Prerequisites
- [ ] Apple Developer Program membership (\$99/year).
- [ ] **Developer ID Application** certificate installed in keychain (or exported as `.p12` for GitHub Actions).
- [ ] App-Specific Password or App Store Connect API Key (`.p8`) for `xcrun notarytool`.
- [ ] Verify `src-tauri/Info.plist` and `src-tauri/native/Entitlements.plist` declare all required TCC permissions:
  - `NSCameraUsageDescription` + `com.apple.security.device.camera`
  - `NSCalendarsUsageDescription` & `NSCalendarsFullAccessUsageDescription` + `com.apple.security.personal-information.calendars`

### Local Release & Notarization Steps
1. Build and sign with Developer ID + Hardened Runtime (`--options runtime --timestamp`):
   ```bash
   APPLE_SIGNING_IDENTITY="Developer ID Application: <Your Name> (<TEAM_ID>)" \
     pnpm release:mac
   ```
   (For local development builds, `ORIS_DEV_SIGNING_IDENTITY` is also accepted by `scripts/signing.mjs`.)
2. Submit the resulting `.dmg` (or zipped `.app`) to Apple Notary Service:
   ```bash
   xcrun notarytool submit <path-to-ORIS-Desktop.dmg> \
     --apple-id "<APPLE_ID>" \
     --team-id "<TEAM_ID>" \
     --password "<APP_SPECIFIC_PASSWORD>" \
     --wait
   ```
3. Staple the notarization ticket and verify Gatekeeper acceptance:
   ```bash
   xcrun stapler staple <path-to-ORIS-Desktop.dmg>
   xcrun stapler validate <path-to-ORIS-Desktop.dmg>
   spctl -a -vv -t open --context context:primary-signature <path-to-ORIS-Desktop.dmg>
   ```
4. Clean-machine verification:
   - [ ] Download `.dmg` via browser (ensures `com.apple.quarantine` xattr is set).
   - [ ] Drag to `/Applications` and launch from Finder with zero Gatekeeper warnings.
   - [ ] Verify TCC prompts (Camera, Calendar, Accessibility / Notifications) show localized explanations and persist across an app update signed by the same Team ID.

### GitHub Actions Release Secrets (`.github/workflows/release.yml`)
When publishing via `git tag vX.Y.Z && git push origin vX.Y.Z`, configure these repository secrets if automating signing/notarization in CI:
- `APPLE_CERTIFICATE` (base64 `.p12`), `APPLE_CERTIFICATE_PASSWORD`
- `APPLE_SIGNING_IDENTITY` (`Developer ID Application: ...`)
- `APPLE_ID`, `APPLE_PASSWORD` (app-specific), `APPLE_TEAM_ID`

---

## 3. Windows Native Acceptance Checklist

Before changing Windows from development/contract-0 mode to public production support (see `docs/service-refactor/TODO.md` for detailed audit items):

- [ ] Complete source audits for PowerShell helper lifecycle races, NSIS temporary self-copy races, and old-source retirement after handoff.
- [ ] Build on native Windows with MSVC / Windows SDK / C++ / RC / Tauri toolchain.
- [ ] Obtain Authenticode code-signing certificate (EV or Azure Trusted Signing) to eliminate SmartScreen warnings.
- [ ] Verify DPAPI secret storage, named-pipe peer identity, tray, global shortcuts, Windows notification capture, audio output/ducking, and sleep/wake recovery on a clean Windows 11 host.
- [ ] Confirm unsupported macOS-only features (SMS database reader, EventKit calendar, Focus mode) degrade cleanly without user-facing errors.

---

## 4. Pre-Release Verification Gate

Run all checks before tagging any release:

```bash
pnpm check
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml --no-default-features --features isolated-release --lib
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --features isolated-release -- -D warnings -A unknown-lints -A clippy::chunks_exact_to_as_chunks -A clippy::question_mark
```
