# Windows native build and packaging

The implementation targets Windows 11 x64. The independent native Service,
framed control plane, shared config/DB/DPAPI store, owner lock and CLI lifecycle
now have source implementations. The headless Rust/test bodies have been checked
for the Windows target in a declaration/typecheck harness. This does not compile
or link the C++ SDK bridge, run a Windows process or verify devices/permissions.

Legacy GUI-only installers are disabled: `package.ps1` fails before certificate,
build or registration work, and default Windows Tauri bundling is disabled. A
Service installation/migration/supervision package still needs implementation and
native acceptance. Do not ship the development artifacts as an installed release.

## Toolchain and native libraries

Use Visual Studio 2022 C++ x64 build tools, a Windows 11 SDK containing C++/WinRT,
CMake, Rust MSVC, Node.js and pnpm. Run `prepare-native.ps1` explicitly from the
x64 Native Tools shell. It downloads the pinned OpenCV 4.12.0 source, verifies its
SHA-256, builds only CPU face-inference modules, and stages DLLs plus the licensed
MSVC runtime. It neither opens devices nor installs a system service.

After preparing native libraries, use the independent builder below. Ordinary
`pnpm tauri dev/build` now targets the client adapter and does not create a complete
Service installation. None of these Windows native workflows has been executed
or accepted here. API, mail, speech, input sensing and camera
capture do not depend on notification permission. Notification listening reports
`package_identity_required` in this mode.

## Independent development build and isolated runtime check

After native dependencies are prepared in the real Windows SDK toolchain:

```text
python scripts/windows/build-service-dev.py --output C:\absolute\new-artifacts
python scripts/test-windows-service.py --artifacts C:\absolute\new-artifacts --output C:\absolute\windows-native-report.json
```

The builder compiles the GUI with a distinct client identity and embedded assets,
then rebuilds Service/CLI without desktop features. It captures actual runtime-role
metadata only from those successful build outputs and hashes each executable.
Native DLLs/models/licenses are copied into a new output directory. No install,
login item, Service process, GUI workflow, source worker or permission prompt is
started by the builder. The build has not been executed on Windows in this task.

`test-windows-service.py` requires an interactive Windows logon. It uses one new
private dataset and synthetic provider values with source/device workers disabled.
It checks no-autostart queries, independent CLI connections, a competing executor,
provider revisions/encryption, dataset-scoped owner credentials, stop and remembered
restart flags. It never invokes the GUI or a real mailbox. A failed/unconfirmed
cleanup is reported explicitly with its exact fixture location. The script has not
run here; its presence/typechecked test bodies are not Windows runtime acceptance.

The unsigned `.runtime.json` sidecars prevent accidentally selecting the wrong
build/role during development. They do not authenticate a release against hostile
software controlling the same user. Installed execution still needs a signed,
validated binding, migration/replay gate and package identity.

## Notification identity and installer work still pending

The earlier `build-identity.ps1`/registration helpers remain reference components
for preserving the external-location package identity. The new Service executable
must own that identity and consent. The legacy GUI-only `package.ps1` flow cannot
be used to ship this refactor. An actual code-signing certificate, coherent
Service/GUI layout, narrow startup replacement, migration/recovery and a signed
installer are separate unfinished gates; no certificate/trust-store changes are
performed automatically.

The generated identity manifest, executable manifest and signing certificate
must use the same Publisher. Increment the application version for a new identity
package; do not overwrite a registered identity version with different contents.
Repairing the same version re-registers it against the current installation
directory; include consent persistence in installer acceptance checks.

Enable notification listening inside ORIS to request OS consent on the UI thread.
Only currently retained Windows toast notifications can be collected. ORIS does
not read other applications' internal message stores or delete their notifications.

## Manual acceptance after code review

Use a clean Windows 11 x64 VM for install/upgrade/uninstall and missing-WebView2
checks. Test camera denial, disconnected devices, Unicode install paths, lock/
sleep and return, and notification consent/denial/revocation using a test source.
Verify AppInfo source identity as well as message text before considering Windows
notification support validated. Do not use production credentials for acceptance.

References: [notification listener](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener),
[external-location identity package](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps),
[Tauri Windows installer](https://tauri.app/distribute/windows-installer/).


## Read-only sealed-package staging

`assemble-service-package.py` accepts the captured development build, a separate
sparse identity MSIX/metadata and a new output path. `--development` permits an
explicit contract-0 preview. Production requires real contract-1 artifacts and an
existing code-signing certificate; current contract-0 output is refused before
signing. It never installs or registers anything. The SDK resource compiler and
sparse identity template now assign the primary identity to `oris-service.exe`;
the GUI manifest does not claim it.

The staging/check path includes bounded inventory, catalog/member trust, embedded
MSIX signature, signing-certificate consistency and Appx primary identity checks.
Native execution/signing has not run here. Keep the legacy GUI-only installer
blocked until installed supervision, binding, migration and rollback are complete.


## Synthetic legacy migration acceptance (not executed here)

```text
python scripts/test-windows-migration.py --artifacts ABSOLUTE-DEVELOPMENT-OUTPUT --output ABSOLUTE-REPORT.json
```

The runner uses only a renamed captured CLI as its old executable, synthetic
SQLite/environment and an absent private old-credential directory. It tests
running-image refusal, copy-once preservation, staged encryption, live executable
exclusion, changed-source refusal and no existing-target merge. All owned helpers
and Services must stop before its fixture is removed. No actual old app, profile,
startup entry, production dataset or signing trust is used. Image/DPAPI/ACL and
migration runtime behavior still require this native execution; source/typecheck
is not a passing native result.

## Developer installed ownership (not executed here)

The CLI now has a development-only immutable install/reconcile/rollback path and
native UUID-scoped Task Scheduler supervision. Use only a private synthetic,
prepared dataset and a new package destination in a disposable interactive test
account. See `docs/service-refactor/INSTALLATION.md` for the binding/journal and
failure rules. `--allow-development-package --no-workers` is required; optional
`--no-start` keeps the registered task disabled. Windows always requires explicit
`--data-dir`. Old code/tasks are retained, with prior tasks disabled; fixture task
and package cleanup must be deliberate in the disposable account because no
uninstall command exists yet.

Acceptance must prove no-start with saved login enabled, exact task action/user/
policy validation, explicit start/stop/restart, GUI exit independence, conflicting
owner refusal, journal interruption recovery and latest-data-preserving rollback.
No such native acceptance has run here. Production installation fails before
cutover: exact old startup replacement and primary sparse identity registration
are unfinished, and installation contract remains zero. This path must not replace
an actual installed ORIS version or import production trust for testing.

## Exact legacy Run transaction acceptance (not executed here)

The new stopped production commit has source support for the captured old
product's exact `ORIS Desktop` current-user Run value. Production activation
remains refused. Developer installations never read or mutate this real value.
Other startup locations, Task Manager overrides and arbitrary command lines are
outside this controller. See the installation document for refusal/recovery rules.

On an interactive Windows test account, the ignored Rust test can exercise the
registry adapter against a UUID key under `HKCU\Software\ORIS-Refactor-Test`,
with the same value name but outside the real startup location:

```text
python scripts/cargo-low-disk.py test --no-default-features --features isolated-release --lib platform::windows_startup::native::tests::native_transaction_preserves_intervening_values_and_reconciles_absence -- --ignored --exact --test-threads=1
```

It checks that a value changed since capture is retained, the exact captured value
is removed transactionally, and absence is forward-idempotent. Its private UUID
key is removed on exit and cleanup failure fails the test. It does not prove
simultaneous transaction conflicts, power loss, image exclusion, actual logon or
the complete production installer. Those require additional native acceptance.

## Native sparse identity deployment source (not executed here)

The new installer source has a current-user PackageManager controller rather than
the old remove-before-register PowerShell sequence. It checks exact publisher/
family/version/manifest/external location and prior installed or legacy signer,
then records before/next identity in the private journal before an OS request.
Unsigned deployment, forced app shutdown, certificate import and other-user
deployment are outside the controller. Registration never removes before adding;
exact journaled uninstall is described below.

Unknown operation outcome remains `identity-registering`; ordinary reconciliation
observes the real target before proceeding and does not send another request.
Only after native completion is independently confirmed may explicit Windows
`service reconcile-install --retry-identity-registration` reissue the same verified
target. Different owners are refused even with that flag. A compatible app rollback
can explicitly select an older identity version without restoring old business data;
equal-version relocation is refused and needs a distinct signed identity version.

Native acceptance must prove initial signed registration, legacy GUI-to-Service
identity/consent continuity, upgrade/downgrade with retained user data, actual
`Package::Current()` on the primary host, multiple/foreign identities, pending/
terminal failures and crash recovery. No production registration or deployment
test ran on this Mac. Contract remains zero and production publication is still
refused while installed launch/cleanup/orchestration and native acceptance remain
incomplete. Do not use the historical identity helper to bypass these gates.

## Installed default and no-argument launch source (not executed here)

The native per-user Known Folder resolver now provides one protected installation
index for all three installed roles. Default resolution checks current user,
installation/database, exact ready binding/package fingerprints, role path and
the running executable's own build/version/installation contract. It never guesses
a legacy directory or creates data on a query. Developer fixtures still require
explicit data; they do not claim the real user's default index.

The no-argument primary app starts/connects its bound task and requests GUI opening
through the Service, after native session observation is active and unblocked.
Direct GUI launch and ordinary CLI queries only connect. This avoids testing the
launcher's own uninitialized observer and does not make GUI exit stop the backend.
Only primary launch failure shows a fixed diagnostic; background failures stay
noninteractive. Unknown GUI request outcome is not automatically retried.

Production install/reconcile now has a user-wide directory guard and journaled
old/new default index. It publishes that index while the data binding is changing,
then publishes ready ownership last. Native acceptance must prove primary shortcut/
direct GUI/CLI resolution, stopped-query behavior, stale executable refusal,
default publication crash windows, competing dataset installs, Known Folder/ACL,
Unicode paths and locked/disconnected sessions. The Tauri Windows GUI route has
not been built or run here. Contract remains zero; deliberate cleanup and full
production orchestration are still pending, and production publication is refused.

## Developer install/uninstall/reinstall native acceptance (not executed here)

```text
python scripts/test-windows-installed-dev.py --artifacts ABSOLUTE-DEVELOPMENT-ARTIFACTS --package ABSOLUTE-SEALED-DEVELOPMENT-PACKAGE --output ABSOLUTE-REPORT.json
```

This declares 21 native checks using a new private dataset, contract-0 package,
disabled workers and only its exact UUID task. It checks no-start, explicit task
start, retained provider revision, current backup, uninstalled startup refusal,
self/unknown-file cleanup refusal, external exact cleanup, database-preserving
reinstall and final task/code cleanup. No GUI, live source, production identity,
default index or trust store is changed by this developer path. It has not run on
Windows here. A failed/unconfirmed task/process cleanup retains its fixture and
reports failure rather than deleting live files.

`service uninstall` leaves data and a current backup plus an inactive ownership
tombstone. `service reconcile-uninstall` resumes the exact recorded removal;
`--retry-identity-removal` is an explicit production recovery choice only after
native completion has been independently checked. Business data/legacy paths
inside OS package storage are refused before identity removal. No package-wide
data-preservation flag or all-user deletion is assumed.

`service cleanup-package --package ABSOLUTE` requires the selected executor stopped
and a CLI outside the target package. It removes only captured uninstall/retired
code whose digests/types/owners still match. Live images, current/default/registered
code and unknown files stop cleanup. Partial deletion is resumable; data is never
purged. Reinstall retained data with explicit `service install` and a new target
directory. Production orchestration/SDK/link/consent/crash acceptance remain open;
Windows installation contract stays zero and production publication is refused.

## Shared production preparation/publication source (not native acceptance)

The CLI no longer hardcodes developer copy/stage behavior internally. Verified
production mode is connected to fresh offline initialization or explicit stopped
legacy conversion, exclusive code copy, native binding/identity/task/default
commit and activation. Actual Windows executables still report contract zero and
reject production before data preparation; do not fabricate a contract or trust
result to run this path.

First legacy install takes all three explicit old data/executable/credential
directory inputs on `service install`; no old directory is inferred or adopted.
New data is marked offline-preparing/prepared, separate from a development marker,
and cannot execute until a ready installed binding exists. Source and managed
dataset cloning are refused. Initialization/conversion errors retain an unconfirmed
DB stage and identify its private path. Current schema support is mandatory for
both upgrade and rollback, and existing credentials/ledgers are never restored
from an older snapshot.

The outer publication journal precedes copy and blocks ordinary activation. It
records exact source/target/data/build/signature/policy. `reconcile-install` can
recover from an already copied verified target before a binding journal existed,
then reuse the matching binding/native journal. A different intent is refused;
keep the recorded source artifact until copy/recovery finishes. Uninstall/cleanup
does not run over a pending publication. The development runner now has 21 checks,
including publication interruption and same-task recovery, and has not run here.

An additional ignored preparation primitive test is available on Windows:

```text
python scripts/cargo-low-disk.py test --no-default-features --features isolated-release --lib platform::windows_preparation::native::tests::private_prepared_data_cannot_start_until_installed_binding_exists -- --ignored --exact --test-threads=1
```

It uses private synthetic data and a non-trust fixture signer to verify actual
DPAPI/SQLite preparation, closed actors, matching data identity and operational
refusal. It does not prove signed installation, trust, registered identity,
permissions, GUI or release acceptance. Native SDK/Tauri build, supported user
entry points and signed/physical acceptance remain required work.

## Owned launcher links (native execution pending)

Production journal source now captures exact previous/new user launcher links and
publishes a no-argument primary Service link in Programs. It retargets only verified
legacy/previous links in the pinned supported paths and retains an existing Desktop
preference. It rejects custom/elevated/expanded/aliased links, never resolves/searches
them, and does not rewrite Desktop/Programs inherited ACLs. The uninstall path
removes only still-owned links. All real shortcut activation and folder layout
behavior remains unverified and production stays blocked at contract zero.

The ignored native roundtrip test uses only a private temporary folder:

```text
python scripts/cargo-low-disk.py test --no-default-features --features isolated-release --lib platform::windows_shortcuts::native::tests::native_launcher_stream_roundtrip_preserves_no_argument_primary_target -- --ignored --exact --test-threads=1
```

The historical helper source now refuses new Service registration/unregistration
and only selects an exact legacy version/external directory/GUI application for
unregister. PowerShell is unavailable on this Mac; the script was not parsed or
executed here. Deployed older copies, old uninstall entries and final distributable
handoff still require implementation/native review. Do not treat a changed repo
script as proof that an installed older helper has been replaced safely.

## Exact old uninstall entry / deployed helper source

The new current-user uninstall registration is journaled and bound to exact
root/version/command/install/data/manifest ownership. Native transactions refuse
changed/foreign/subkey/unknown metadata. It targets the primary `--uninstall` mode,
which stages a sealed un-packaged helper outside the code being removed, waits
for its launcher to exit, and shows data-preserving completion/pending cleanup UI.
Private helper cache and logs are retained for recovery. No UI path was executed
here, and there is no contract/acceptance bypass for this mode.

Actual legacy helper handoff is now implemented for the pinned known bytes or a
prior exact approved guard. It captures raw recovery bytes, preserves folder ACLs
and checks/fences the captured root uninstaller through commit. Unknown scripts
or changed uninstall ownership are not adopted, and no old uninstaller is run.
Already loaded PowerShell and temporary self-copy NSIS behavior still require
native race verification; do not infer safety of those cases from root fencing.

Windows copied backup/package/migration/helper flushes use write-capable handles;
the prior read-only flush would fail the Win32 access requirement. Real SDK/GUI/
PowerShell/identity/consent/sharing/power-loss and final distribution remain gates.
Production execution remains refused with installation contract zero.
