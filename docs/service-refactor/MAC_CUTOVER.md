# macOS production cutover runbook

This is a reviewable procedure, not authorization to execute against the real
installation. The current ad-hoc QA package is not an input to this procedure.
Real data access, old-app shutdown, permission changes and replacement of
`/Applications/ORIS.app` require separate user authorization.

## Preconditions and stop conditions

Use the final signed, reviewed package from a separate writable artifact path,
with its signing team matching the existing app. Public distribution additionally
requires Developer ID/notarization and Gatekeeper acceptance. `release:mac` uses
an existing identity and does not establish those results by itself.

Run as the logged-in account, never with `sudo` or a substituted HOME. Production
data is that account's canonical `~/.oris`. The application parent must already
exist and permit that account's exclusive installer lock and app rename. If it
does not, stop and resolve the destination with the user; do not elevate or
change ownership automatically. Do not guess a second app/data location.

Stop for a mismatched signer, unknown legacy login item, unsupported/corrupt
schema, unsafe path, busy executor, missing replay fence or incomplete journal.
Keep all app/data/backup artifacts. Do not delete metadata, restore a stale DB,
invoke an old uninstaller, bypass a gate or start another executor to continue.

## 1. Inspect the final artifact

Set the exact approved artifact path; do not use the mounted read-only DMG or a
temporary QA fixture. This inspection does not open business storage:

```sh
ORIS_ARTIFACT="/absolute/reviewed/ORIS.app"
ORIS_TOOL="$ORIS_ARTIFACT/Contents/MacOS/oris"
ORIS_DATA="$HOME/.oris"
ORIS_TARGET="/Applications/ORIS.app"
"$ORIS_TOOL" service package-check --package "$ORIS_ARTIFACT"
```

Do not add `--allow-development-package`. Review the returned build/layout and
supported schema, the distribution hash and signing/notarization evidence before
proceeding. Package inspection alone does not accept permission continuity.

## 2. Stop the known old executor and select the data path

After authorization, quit the old GUI from its menu-bar Quit action. Closing its
window is insufficient. Do not kill processes by name or remove loosely named
login items. The installer validates only the exact known old app/login-file
shape; a different registration requires review. Recovery and installation
acquire the dataset/legacy locks and refuse an active owner.

Select exactly one of these cases based on approved metadata inspection:

- Existing `~/.oris/oris.sqlite`: preserve this current dataset in place. Prepare
  it offline as shown below; do not import or merge another copy.
- No `~/.oris`, but the known legacy release data directory exists: use explicit
  `service migrate` into the absent target. It makes a WAL-aware prepared copy and
  keeps the original. Substitute the verified canonical legacy path, never an
  inferred development directory:

  ```sh
  "$ORIS_TOOL" --data-dir "$ORIS_DATA" service migrate \
    --legacy-data-dir "/absolute/verified/legacy-release-data"
  ```

- No current or legacy dataset: the installer creates a fresh prepared dataset.
- Any partial/current-directory conflict, ambiguous source or missing DB: stop
  for review. Do not remove the directory to make installation pass.

For the existing current dataset, the following commands require the owner
stopped. Capture their returned backup/receipt paths without printing credentials:

```sh
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service backup
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service prepare
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service recovery-status
```

The backup contains committed WAL state and config/credential metadata. Keep it
private. Preparation reconciles durable receipts/cursors/claims and unknown
started effects; it does not replay them or install an app.

## 3. Publish the package while keeping execution stopped

```sh
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service install \
  --package "$ORIS_ARTIFACT" --target-app "$ORIS_TARGET" --no-start
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service installation-status
```

Record the returned installation UUID, build, current backup and previous-app
path. The installer preserves the previous app, takes a fresh current-data backup,
publishes a durable journal and replaces only the exact bound launchd/login
definitions. `--no-start` leaves the scoped job unloaded. Never drag-copy the app
over the target as a substitute for this operation.

If publication is interrupted, retain all files, ensure the executor is stopped,
and reconcile the recorded exact installation forward:

```sh
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service reconcile-install --no-start
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service installation-status
```

A changed source, target, credential state or installation owner may require
diagnosis. Do not automatically loop retries or restore old metadata.

## 4. Explicit activation and installed acceptance

After reviewing the ready binding and any native consent requirements, activate
through the installed CLI:

```sh
"$ORIS_TARGET/Contents/MacOS/oris" service start
"$ORIS_TARGET/Contents/MacOS/oris" service status
"$ORIS_TARGET/Contents/MacOS/oris" service open
```

Accept migrated configuration/messages and source compatibility with an authorized
bounded sample. Check actual audio/playback and handled-state distinctions,
permissions, physical shortcut delivery, lock/unlock/sleep/wake and login behavior.
Close the client window and confirm the same backend remains; reopen it, then
use Command+Q and confirm both the client and backend exit without a supervisor
restart. Explicitly stop the backend and confirm GUI reconnect does not restart
it. Starting real workers can collect
messages and trigger approved automation, so synthetic fixture evidence does not
authorize or replace this stage.

## 5. Compatible rollback or forward repair

Use a separately verified package supporting the current installation/startup
and schema contracts. A preserved old GUI-hosted app is historical evidence; it
cannot be launched as a Service rollback target. First migration therefore has no
automatic return to the old GUI executor. If no compatible prior Service package
exists, keep execution stopped and repair forward.

```sh
"$ORIS_TARGET/Contents/MacOS/oris" service stop
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service rollback \
  --package "/absolute/verified/compatible/ORIS.app" \
  --target-app "$ORIS_TARGET" --no-start
"$ORIS_TOOL" --data-dir "$ORIS_DATA" service installation-status
```

Rollback replaces code while preserving latest business data, valid credentials,
receipts, fingerprints and replay fences. Re-review before explicit activation.
Do not restore the initial DB backup and resume: it can resurrect acknowledged
work or revoked tokens. Keep journals/previous apps/backups until acceptance and
recovery retention have been separately agreed.

## Evidence boundary

Private synthetic package/installed/GUI fixtures cover the mechanics above with
workers disabled and an inert legacy-app fixture. Genuine old-GUI migration,
release certificate continuity and final signed-host permissions remain open in
[TODO.md](TODO.md). This runbook does not claim those steps were executed.
