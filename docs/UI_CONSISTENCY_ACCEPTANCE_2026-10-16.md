# Interface consistency acceptance — 2026-10-16

## Reviewed checklist

- [x] Supplementary reading uses the existing right-side Sheet. SMS guidance and webhook help share a 560-point maximum; historical mail uses 720 points for long original text. Headers, close controls and scroll containers follow one pattern.
- [x] Mail results, evidence, original text and technical references stay inside one drawer. Internal forward/back navigation preserves the category, loaded items and scroll position. A browser check returned to exactly 961 pixels. Original text is loaded only on request; inspecting evidence does not start AI or fetch the original.
- [x] Automation history and single-run output use right drawers. Selecting a run in history navigates inside the existing drawer, rather than stacking another. Back restores row focus and scroll. Refresh errors remain visible while reading an execution.
- [x] SMS main content is reduced to access/collection state, the source switch, exclusions and a guidance entry beside Save. AI processing is explained once near the switch; counts, coverage, synchronization setup, expiry and unverified sender labels are in the drawer.
- [x] Automatic SMS checks reuse PermissionsProvider startup, foreground, visibility and visible-window periodic checks. Existing two-second coalescing is retained. SMS watcher and foreground checks share a short metadata cache; the final permission check before delivery remains uncached.
- [x] Metadata probing is allowed without unlocking message history, reads no message body, requests no authorization and enables no source. Valid probes preserve watching/needs-AI state and counts; permission loss overrides stale available state. Only denied permission displays the system-settings action. Other states do not repeatedly ask for authorization.
- [x] SMS uses the shared service-address/model/key readiness result. Its configuration action opens the AI Summary section. Capability availability is explicitly distinct from successful iPhone synchronization. System wording uses 完全磁盘访问; restarting is conditional on a system prompt.
- [x] Pending, history and archived rows put the checkbox in a right-hand sibling lane. The wrapper owns hover, divider and the full selection background. Current detail and batch selection use distinct state and a visible current-detail label. Selecting other rows does not change the detail or trigger playback.
- [x] Select-all has three visual states: empty, check and minus. Browser computed styles verified the check is hidden and minus visible for mixed state, and the reverse for checked state. Scope changes clear selection. Existing partial-failure behavior remains tested.
- [x] Wide history retains the established 1:2 master/detail layout (measured 363.33 and 726.67 pixels). Narrow windows retain the primary message drawer. Closing it restores focus to the original row; Escape and keyboard Space were checked in the browser fixture.
- [x] The presence-settings button's local zero-padding override was removed. Its small-button padding, gear gap and collapsed icon behavior remain intact; measured left padding is nonzero. Global button padding was not changed.

## Intentional exceptions

Source and automation editors, password entry, exact-speech entry, token confirmation and destructive confirmations retain their existing modal/form responsibilities. The speech service/model advanced disclosure contains editable fields in the same save transaction and remains a form disclosure, not a reading drawer. The previously approved interactive disabled-analysis configuration tooltip is unchanged. Wide inbox/history primary detail panes are not converted into secondary drawers.

## Evidence and verification

Frontend: 146 tests passed. Backend: 152 tests passed. Type checking and lint passed. Browser fixtures covered pending/history/archive selection, mixed/all/none icons, long labels, 820×600 layouts, sidebar expansion/collapse, SMS permission/readiness states, AI settings navigation, mail evidence/original/reference navigation, automation output/history, webhook help, scroll restoration and focus restoration.

Evidence is delivered under `~/Downloads/ORIS-2026-10-16-ui-consistency/screenshots` and `verification`. All browser data was synthetic. No real source was enabled/disabled, no system authorization was granted, no real clipboard was read or written, no actual message was played, and no installed application was replaced or launched. Native foreground events and the installed application's actual permission transition remain user acceptance boundaries; mocked lifecycle checks are not represented as that evidence.

Release verification runs against the frozen source snapshot and is recorded outside it: App/DMG signatures, disk-image integrity, bundled dependency resolution, mounted-image equivalence, original ORIS logo equivalence and source hashes. Development signing is not notarization or Gatekeeper approval. Cleanup only removes inactive build caches, preserving installed applications, user data and mounted images.
