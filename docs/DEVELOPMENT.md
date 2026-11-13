# Development checks

Use the existing package lock and toolchain. Formatting changes should be kept
separate from behavior changes when reviewing a diff.

## Formatting

| Source | Formatter | Write | Check |
| --- | --- | --- | --- |
| TypeScript, TSX, CSS, JSON and JavaScript | Prettier with the existing Tailwind plugin | `pnpm format` | `pnpm format:check` |
| Rust | rustfmt from the installed Rust toolchain | `pnpm format:rust` | `pnpm format:rust:check` |
| Python scripts | Ruff 0.17.2 through uv | `pnpm format:python` | `pnpm format:python:check` |
| Swift | Xcode swift-format | `xcrun swift-format format --in-place FILE.swift` | Compare `xcrun swift-format format FILE.swift` with the file |
| C++, headers and Objective-C++ | Xcode clang-format and `.clang-format` | `xcrun clang-format -i FILE.cpp` | `xcrun clang-format --dry-run --Werror FILE.cpp` |

Prettier targets project source/configuration explicitly. Dependency trees, Rust
build output, generated Tauri schemas, release snapshots and lockfiles are excluded.
Use the same Xcode version for native formatting. PowerShell and NSIS files retain
their existing style; no unverified formatter rewrites their quoting or commands.

## Frontend and scripts

```sh
pnpm lint
pnpm lint:rust
pnpm audit:i18n
pnpm build
pnpm test --maxWorkers=1
uv tool run --from ruff==0.17.2 ruff check scripts --select F
python3 -m unittest discover -s scripts/hooks -p 'test_*.py'
pnpm test:tooling
```

Preserve regression tests. Synthetic test data, copied applications, compiler
caches and captured logs are disposable; a test source file is not disposable
merely because it was written during the refactor. Confirm that an owned fixture
process has stopped before removing its data. Preserve unknown/live fixtures.
Do not remove real application data, credentials, installed packages or recovery
backups during source cleanup.

## Service and GUI compilation

The bounded wrapper reuses `src-tauri/target`, disables incremental/debug-symbol
bloat, uses one Cargo build job and refuses builds below 12 GiB free disk.

```sh
python3 scripts/cargo-low-disk.py test --no-default-features --features isolated-release --lib
python3 scripts/cargo-low-disk.py check --features isolated-release --all-targets
python3 scripts/cargo-low-disk.py build --no-default-features --features isolated-release --bins
node --test scripts/release-mac.check.mjs
```

Run headless executable builds after desktop builds, because the same target
paths can otherwise contain binaries built with the desktop feature enabled.
See [isolated runtime checks](service-refactor/DEVELOPMENT.md) for fixture commands,
[installation](service-refactor/MAC_CUTOVER.md) for later reviewed publication, and
[TODO.md](service-refactor/TODO.md) for unaccepted native/platform scenarios.

## Editor diagnostics

The current Mac Service/GUI build uses `isolated-release`; `desktop` alone leaves
its Service entry point disabled and makes reachable backend code appear unused.
The tracked Zed and VS Code workspace settings enable that feature for both
rust-analyzer analysis and Clippy checks. They retain diagnostics and use the
same single-worker/no-debug-symbol Cargo policy as the command-line checks.
Reload the Rust language server if an editor retains diagnostics from the old graph.
`app/tasks.rs` owns background-task cancellation/draining and is not dead code.

Use the feature-qualified commands above when checking the application. The
legacy non-isolated client graph is not the installed Service configuration;
changing Cargo's default features would also change its data-directory behavior.
The default-feature test graph still has its own TOML dev dependency for config
serialization tests.

The small `src-tauri/patches/imap-proto` dependency patch removes deprecated macro
expression semicolons without upgrading the IMAP API or disabling a warning.
See its README and retained upstream licenses.

References: [Zed Rust configuration](https://zed.dev/docs/languages/rust),
[Cargo dependency overrides](https://doc.rust-lang.org/cargo/reference/overriding-dependencies.html).

## Documentation entry points

- [ARCHITECTURE.md](ARCHITECTURE.md): current executable and data ownership.
- [HANDOFF.md](service-refactor/HANDOFF.md): accepted Mac delivery and artifact provenance.
- [TODO.md](service-refactor/TODO.md): one register for deferred work.
- [ACTIONS.md](service-refactor/ACTIONS.md) and its JSON register: compatibility coverage.
- [INSTALLATION.md](service-refactor/INSTALLATION.md): platform installation contracts.
- Dated acceptance documents and verification JSON: historical evidence, not proof
  that the current source or installed package has passed the same check.

The superseded running STATE log and old RESUME/IMPLEMENTATION_STATUS/static-review
snapshots were removed during maintenance. Their relevant current outcomes remain
in HANDOFF and TODO; raw pre-cleanup content is in the external review backup.

## Earlier cleanup verification on 2026-10-23

After cleanup, the headless library passed 381 tests with 2 remote-provider tests
ignored; the frontend passed 259 tests. Six tests were removed together with the
unreferenced old startup migration module. Current recovery/installation tests
remain. Lint, frontend build, all-target desktop Clippy compilation, headless bins,
Windows Rust module/test typechecks and formatting checks passed. Clippy still
has classified warnings; compilation is not a zero-warning claim.

Preview, configuration migration and paging fixtures passed and left no fixture
directories. The full package fixture refused mixed build IDs between the old
GUI sample and newly built headless binaries, and removed its failed staging
directory. A fresh matching GUI build is required before that package check can
pass; no release artifact or installation was produced by maintenance.

## Structural maintenance checks

`pnpm lint:rust` treats project Rust warnings as errors for the desktop-enabled
standalone build, including tests. Test-only helpers and Windows-only routines
are scoped with cfg attributes rather than blanket dead-code allowances. Six
transaction/pipeline argument lists and the transient SMS classification enum
retain local, documented Clippy expectations; do not add wrapper types or heap
allocations solely to satisfy those size/count heuristics.

Core feature modules share the same owner and runtime mutex. Camera and refresh
fields are grouped without introducing new locks. Page extraction preserves the
original component props, state, effects and JSX; no routing or API changed.

## Final structural maintenance regression

The complete local maintenance regression passed: 259 frontend tests, 381
headless Rust tests, 383 desktop-enabled Rust tests, 8 Python hook tests and
9 Node tooling tests. Both Rust feature configurations pass Clippy with warnings
as errors, with the seven documented local expectations above. The language
catalog audit and formatting checks pass. Two remote AI tests remain opt-in.

Current-source Windows core and transport checks pass without claiming native
Windows execution. Isolated control, preview, configuration migration, mail draft
lifecycle, pagination/large content, recovery, app packaging, native workers and
private installed upgrade/rollback checks passed. The last two use the existing
Apple Development identity, private synthetic data and temporary application
paths. No real installation, credential, source or reminder was changed.

Test fixture trees were removed after confirming shutdown and absence of fixture
application registrations. Historical fixture paths in individual reports no
longer identify retained data. See `service-refactor/verification/maintenance-regression.json`
for the source checkpoint and exact scope. The Cargo future-compatibility warning
for `imap-proto 0.10.2` remains an upstream dependency follow-up.

## Application and backend module separation

The application entry only assembles providers. Workspace navigation, header,
content routing, player controls and speech input use separate existing UI
components. API wire types and preview fixtures retain their exports through
`lib/api.ts`, with their definitions in dedicated modules.

Scheduler workers, mail decoding/history, provider transport/classification,
control connection handling, and database source/job/retention operations are
grouped by responsibility. Fifty-six existing regression modules were moved to
adjacent files without removing tests. After extraction, the desktop-enabled
Rust suite still passes 383 tests with 2 opt-in remote tests ignored; frontend
regression still passes 259 tests. Strict Clippy and Windows core typechecks pass.
