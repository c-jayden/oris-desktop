# Code map

Folders group code by its main job. They are modules in one Rust crate, not
separate apps or separate copies of the message queue.

## Frontend

```text
src/
  App.tsx                 App entry, navigation, and player bar
  pages/                  Inbox, connections, automations, and settings
  components/oris/        ORIS-specific controls and permission screen
  components/ui/          Shared shadcn UI controls
  lib/                    Tauri calls, shared state, permissions, and display helpers
  index.css               Shared colors and layout
```

Pages send actions through `lib/api.ts`. `lib/workspace.tsx` reads the Rust
snapshot and refreshes it after changes. React does not own a second queue.
`lib/permissions.tsx` controls access to the workspace using real system checks.

## Rust backend

```text
src-tauri/src/
  main.rs                 Start the desktop process
  lib.rs                  Connect Tauri, the menu bar, and background workers
  app/
    commands.rs           Tauri commands called by React
    core.rs               Shared app actions and current runtime state
    scheduler.rs          Presence, summary, collection, and playback loops
    gate_tests.rs         Tests for playback approval rules
  domain/
    model.rs              Shared data types and small data rules
  storage/
    db.rs                 SQLite messages, jobs, sources, and saved progress
    config.rs             Settings validation and environment overrides
    secrets.rs            Environment and Keychain credentials
  integrations/
    api.rs                HTTP requests from other apps
    mail.rs               Read-only IMAP connection and message parsing
    services.rs           MiniMax audio and AI summary requests
    automation.rs         Fixed scripts selected by the user
  platform/
    camera.rs             Camera device list and in-memory preview commands
    native.rs             Rust calls into the macOS bridge
    face.rs               Owner enrollment and face feature comparison
    notifications.rs      macOS notification database and visible banners
    speech.rs             Local audio device and player thread
```

Each `mod.rs` lists the files in that folder. `pub(crate)` lets other modules
inside this app use a module; it does not expose that module to other crates.

`domain` contains data rules and does not depend on the UI or device services.
`app` connects the other modules to complete a user action. The HTTP entry in
`integrations/api.rs` also calls `app/core.rs`, so both entry points share the
same rules and state. These folders describe responsibilities, not a strict
one-way dependency hierarchy.

## Follow one message

1. React calls `app/commands.rs`, or an external app calls `integrations/api.rs`.
2. `app/core.rs` checks the request and sends it to `storage/db.rs`.
3. SQLite saves the original message, its job, and the request retry key.
4. `app/scheduler.rs` asks `integrations/services.rs` for a summary if needed.
5. The scheduler checks permissions and identity, then requests MiniMax audio.
6. `platform/speech.rs` prepares the audio without sound. The scheduler checks
   again before starting playback, including a fresh identity check for private text.
7. Rust saves progress and emits a change event. React reads the new snapshot.

For identity work, start with `app/scheduler.rs`, then `platform/face.rs` and
`platform/native.rs`. For message storage, start with `domain/model.rs` and
`storage/db.rs`. For voice provider changes, start with `integrations/services.rs`.

## Native code and build tools

`src-tauri/native/Bridge.swift` uses macOS APIs. `Camera.swift` owns the shared
camera session, preview frame buffer, and short identity samples. `FaceBridge.cpp` runs the OpenCV
models. `src-tauri/build.rs` compiles these bridges and bundles native libraries.
The `scripts/` folder contains native preparation and packaging helpers.
These build paths stay separate from the Rust source module folders.

Keep tests close to the code they check. Existing Rust test modules stay in their
source files; shared playback-rule tests live in `app/gate_tests.rs`. Frontend
tests stay beside their components or helpers.
