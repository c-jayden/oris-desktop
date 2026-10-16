# Native code alert design acceptance — 2026-10-16

## Approved design

Implemented the approved minimal direction in the existing AppKit panel. The baseline is 384 × 192 logical points, with an 18-point side inset, a 24-point ORIS mark, a compact source header and right-aligned close action, centered purpose, one unboxed monospaced code, a lavender copy button, and a centered outlined status icon. The exact existing `icons/tray-pending/72x72.png` pixel ring is bundled as `code-alert-mark.png`; no substitute brand asset was generated.

The code uses a 40-point monospaced font and two-point tracking. Four-, six-, eight-, and ten-character codes are supported; longer codes shrink only enough to retain the adjacent copy control. Long sources use a middle ellipsis with the full source available as a tooltip. Purpose text wraps to two lines, and a narrow screen or pending-alert count can increase the panel height. Purpose text remains the supplied email subject; no new AI purpose claim was introduced.

The copy button and status reflect actual clipboard-writer results: success says “已复制到剪贴板”; failure shows an error icon, “复制失败，请重试”, and “重试复制”. A manual retry uses the same guarded write operation. Neither styling nor rendering can mark a failed write as successful.

## Scope preservation

The extraction policy, live-mail classifier, expiry checks, durable duplicate claims, queue order, lock guard, clipboard writer, and nonactivating panel behavior are retained. The extraction, live classification and database-claim sources were compared byte-for-byte with build `mac-ICZcd7`. Native changes are presentation, resource loading, layout adaptation, and UI copy only.

## Verification performed this round

The standalone Swift fixture compiles the production panel with a fake clipboard. It renders real AppKit views offscreen and verifies:

- approved six-digit composition at 384 × 192 points;
- real ORIS asset presence, source/purpose adaptation, four/eight/ten-character codes, missing metadata and a 320-point narrow layout;
- code/button centering, non-overlap, containment, and the close action's right alignment;
- failed copying followed by the real button action's successful retry;
- preserved clipboard contents after the user copies unrelated content;
- FIFO ordering, duplicate suppression, pending-count presentation and the actual close action;
- expiry, blocked manual copying, clearing an active and queued alert on lock, and no delayed copy after unlock;
- non-key/non-main panels, disabled window sharing and right-top work-area positioning including negative display origins.

The render was visually compared with the approved reference, then checked once more after the long-text adjustment. No actual email, provider call, live code, system clipboard write, installed application launch or installation was involved. Physical multi-monitor transitions, real lock notifications and OS clipboard writes remain installation-time acceptance items. Earlier frontend/backend suite results are documented separately; they are not presented as a fresh run for this visual-only change.

## Delivery checks

The final Mac release uses a frozen source snapshot. Delivery evidence includes a source SHA-256 manifest, App/DMG signature verification, disk-image integrity, bundled dependency inspection, mounted-image comparison and byte-for-byte logo verification. Apple Development signing is not notarization or Gatekeeper approval. Only unused build caches may be removed after checking for open files and mounted images; installed applications and user data remain untouched.
