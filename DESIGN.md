# ORIS Desktop interface

An assistant voice endpoint that makes received information audible and makes
waiting, speaking, held and failed work understandable. The primary action is
listening to ORIS; history supports review, retry and independent handling.
Chinese UI labels use actionable errors and original-source context.

## Interaction direction

- Start with voice and a useful source; a camera is optional.
- Explain activity-based presence and the idle threshold in ordinary language.
- Make mute and refresh-and-speak easy to reach without opening history.
- Show a recovery briefing and its original events as related work.
- Keep failed summaries pending, with retry and explicit original playback.
- Keep optional history unlock separate from speech and source connectivity.
- Show capability-specific setup and failures; no global permission wall.
- Keep legacy sensitivity classes out of the UI. Notification source editors
  separate app selection and announcement settings into two tabs. Editing opens
  announcement settings; adding opens app selection. Settings expose AI
  organization, sender-only announcements, per-sender debounce, and return batching.
  Sender-only mode explains local body retention and disables AI organization
  without discarding the saved AI preference.

## Visual system implemented in source

- System sans-serif fonts, including platform Chinese fallbacks; monospace for
  IDs and endpoint values.
- Light: white content, #f7f7f9 navigation, #25232b text, #7453bf accent.
- Dark: #1c1b1f content, #222125 navigation, #eeeaf3 text, #b19add accent.
- Semantic Tailwind v4 tokens, shadcn Radix controls and Lucide icons.
- Flat message rows and restrained dividers; detail becomes a sheet in a narrow
  window. Playback controls do not cover scrollable content.
- Notification details name the app and sender once in the heading. Originals
  form a compact chronological list with a timestamp directly above each body,
  restrained separators, and a reading-style load-more action. Notification pages
  load up to ten originals, within a bounded payload. List and detail headings use
  the same source-aware title. Return briefings identify each original source
  when their contents span multiple senders. Mail-specific headers,
  sender repeats, and visible body labels are omitted from notification originals.
- Code-native pixel O conveys verification/playback and respects reduced motion.
- A shared 17-by-17 pixel map gives the O a dense right arc and sparse left edge.
  macOS Dock artwork uses a light rounded tile; its menu-bar icon uses a separate
  transparent monochrome template. Platform tray assets follow their native
  rendering requirements.
- Native title-bar controls, persistent tray/menu-bar behavior and explicit Quit.

## Verification boundary

The September 26 changes were source edits and static review only. No app,
browser, compiler or build was run. Windows WebView2 and macOS WebKit appearance,
focus order, accessible labels, tray controls and both themes require later
runtime acceptance. Historical mocked UI checks do not validate this revision.

## Reminder surface refinement — 2026-11-13

The main reminder view is a flat plan list with schedule, next time and compact
controls. Tabs separate plans, actionable occurrences and ended plans. Manual
creation and natural-language AI drafting open a side panel; the main page does not retain a
wide inline form. AI asks for unclear details and preview renders human-readable schedules, counts
and end times before creation. Missing time anchors use explicit fields, never inferred clocks.
Generic speech creation/refresh controls remain on the other workspace pages.
Token values have their own wrapping style rather than the scrolling code-block
style. Shared semantic colors, native controls, fields, tabs and empty states stay
consistent with the existing application.
