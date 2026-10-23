# Deferred follow-up work

This is the single register of work deferred from the completed Mac refactor
source delivery by Jayden H on 2026-10-23. These items are **not tested/accepted**
merely because the current delivery can close. Completed evidence is in
HANDOFF.md and COMPLETION_AUDIT.md. No reminder or scheduled follow-up was created.

## Apply the final SMS recovery fix locally

- [ ] Build a new same-team signed candidate including the unfinished-SMS-claim
  fix and verify its package. Installed `mac-jVGCQm` predates this source fix.
- [ ] Arrange explicit installation of that reviewed candidate and a bounded
  installed regression. Do not silently overwrite the current app or edit live
  SMS data/claims. No evidence establishes that a real message was lost.

## Additional Mac runtime acceptance

- [ ] Trigger genuine new SMS/notification/mail/external events using the existing
  configured rules. User deferred new events; permission readiness and historical
  authenticated HTTP reads do not establish new-event delivery.
- [ ] Verify full system sleep/wake with reliable OS evidence. User performed
  sleep/wake and the same owner/client recovered, but no full OS sleep/wake pair
  was established. Supplement active-playback interruption and device disconnect/
  reconnect scenarios. Do not change power/security settings to force a result.
- [ ] Verify actual logout/login later if desired. User deferred logout to keep
  the current session; login-start implementation/code review is accepted for
  this delivery. The original autostart=false preference remains unchanged.
- [ ] Exercise physical shortcut delivery if shortcuts are configured. Current
  user settings have no shortcuts; registration alone is not delivery.
- [ ] If appropriate, supplement private signed installation/recovery/latest-data
  rollback fixtures with installed upgrade/recovery acceptance. No intentionally
  interrupted real dataset or real rollback was claimed; retain backups and
  current credentials/data throughout any later maintenance.

## Public macOS distribution

- [ ] Obtain a Developer ID Application certificate. User confirmed none is
  available and deferred formal signing/notarization.
- [ ] Sign the final release with Developer ID, submit notarization, staple the
  ticket and verify the stapled deliverable.
- [ ] Accept clean-machine Gatekeeper/Finder launch and signer continuity.
  Current local `mac-jVGCQm` is Apple Development signed and not notarized; local
  Finder success is not public-distribution acceptance.

## Windows implementation audits and native acceptance

User deferred Windows until an environment is available. Preserve production
runtime contract `0` and continue refusing production invocation. SMS is explicitly
unsupported on Windows. Source/typechecks are not native execution evidence.

- [ ] Finish the already loaded PowerShell helper lifecycle/race audit.
- [ ] Finish the temporary NSIS self-copy race audit; exact root-image fencing
  alone does not prove this invariant.
- [ ] Finish legitimate old-source retirement/removal after handoff. These three
  are unfinished implementation audits, not just missing hardware tests; fix any
  discovered gap before enabling production.
- [ ] Build using the actual Windows SDK/C++/RC/link/Tauri toolchain; run PowerShell
  parser/runtime and the private native acceptance runners.
- [ ] Verify signed catalog/MSIX identity, publisher/consent/current host, DPAPI,
  ACL/reparse/sharing protections, named-pipe peer identity, registry transactions,
  exact task/default/shortcut/uninstall ownership and deployed-helper handoff.
- [ ] Exercise migration, upgrade, latest-data rollback, uninstall/reinstall,
  partial cleanup, busy/crash/timeout/unknown outcomes and retained data/journals.
- [ ] Accept native GUI, tray, shortcuts, notifications, audio/camera and session
  lifecycle on the final installed host before changing the runtime contract.
