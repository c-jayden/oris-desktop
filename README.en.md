# ORIS Desktop

<p align="center">
  <a href="./README.md">中文</a> | <strong>English</strong>
</p>

<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg" alt="MIT License" /></a>
  <img src="https://img.shields.io/badge/Platform-macOS%20%7C%20Windows-lightgrey.svg" alt="Platform: macOS | Windows" />
  <a href="https://github.com/c-jayden/oris-desktop/releases"><img src="https://img.shields.io/github/v/release/c-jayden/oris-desktop?include_prereleases&label=Release" alt="Release" /></a>
</p>

A local-first desktop AI message briefing and voice notification assistant built around a standalone Rust service (`oris-service`), a CLI (`oris`), and a Tauri 2 desktop client.

## Key Features

- **Multi-Source Ingestion**: Collects messages from the local HTTP API / webhooks, read-only IMAP mailboxes, and system notifications into a single persistent SQLite queue.
- **AI Briefings & Verification Code Popups**: Summarizes incoming events into spoken briefings, while extracting verification codes into dedicated floating popups without speaking them aloud.
- **Presence & Focus Awareness**: Uses keyboard/mouse activity and optional local camera checks (YuNet / SFace), along with mute, meeting detection, and quiet hours, to hold messages while you are away and brief you when you return.
- **Natural-Language Reminders**: Manage one-time, daily, and interval reminder plans manually or draft them from natural language with AI preview before saving.
- **MiniMax TTS & Floating Captions**: Built-in speech synthesis, custom pronunciation rules, and non-activating floating captions.

## Supported Platforms

- **macOS** (Apple Silicon)
- **Windows 10 / 11** (x64)

> Official desktop packaging is not provided for Linux, though the Rust core service remains portable.

## Quick Start

### 1. Download

Download the latest prebuilt package (Beta) for your platform from [GitHub Releases](https://github.com/c-jayden/oris-desktop/releases).

### 2. Configure

- **Voice Playback**: Add your MiniMax API key in Settings for exact and manual speech.
- **AI Summaries & Reminders**: Configure an OpenAI-compatible endpoint (`/v1` or `/chat/completions`) in Settings.
- **Mail & Notifications**: IMAP accounts and OS notification listeners are optional and enabled per feature. See [`.env.example`](./.env.example) for development environment variables.

## Local HTTP API

Listens on `http://127.0.0.1:17653` by default (check **Connections → External requests** in the app for the active address). Create a source in the app to obtain a Bearer token:

```sh
curl --fail-with-body "http://127.0.0.1:17653/v1/speak" \
  -H "Authorization: Bearer $ORIS_HTTP_TOKEN" \
  -H "Idempotency-Key: $(uuidgen)" \
  -H "Content-Type: application/json" \
  --data '{"text":"Build completed.","ttl_seconds":3600}'
```

- `/v1/speak`: Speaks the exact text verbatim, bypassing event AI summarization and batching.
- `/v1/events`: Submits structured events for source-configured AI summarization and batching.

## Development

Stack: Tauri 2 · Rust (Axum + SQLite) · React 19 · TypeScript · Tailwind CSS v4

```bash
pnpm install --frozen-lockfile
pnpm check            # Typecheck, lint, i18n audit, format check, and unit tests
pnpm lint:rust        # Rust Clippy checks
pnpm tauri dev        # Launch desktop dev environment
pnpm tauri build      # Build desktop installer
```

## Documentation

- [Product Behavior](./PRODUCT.md)
- [Architecture](./docs/ARCHITECTURE.md)
- [Development Guide](./docs/DEVELOPMENT.md)
- [macOS Standalone Release](./docs/MAC_RELEASE.md)
- [Windows Native & Packaging Guide](./scripts/windows/README.md)
- [Changelog](./CHANGELOG.md)

## License

Licensed under the [MIT License](./LICENSE). Third-party licenses for bundled local face models and native libraries are documented in [MODEL_LICENSES.md](./src-tauri/resources/MODEL_LICENSES.md).
