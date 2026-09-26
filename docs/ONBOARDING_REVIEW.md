# Onboarding review — September 26, 2026

## Current direction

The setup flow starts with a speaking mode, followed by voice, a source and an
audition. Camera enrollment is needed only for a user-selected camera feature.
A missing camera or optional notification permission cannot prevent entry into
the workspace, API reception or mailbox setup.

- Activity mode is ready without camera enrollment. Its configurable input-idle
  threshold also governs camera checks when optional assistance is selected.
- Manual mode remains a complete way to use the voice endpoint.
- Voice setup requires a successful test of the saved MiniMax configuration.
  A signature ties evidence to configuration/credentials without storing a key.
- Only one source type is needed. API readiness means a token and running local
  receiver, not proof of an actual external delivery.
- Notification availability is checked separately from source selection. A
  platform permission or Windows package-identity limitation is shown locally.
- IMAP accepts platform-stored credentials or an environment reference; setup
  evidence comes from a connection test rather than merely filling fields.
- The audition has a tracked job ID. Only its completed playback establishes the
  sample milestone; cleanup does not erase that milestone.
- Source and voice setup visits retain guided return behavior. One-time token
  dialogs close before returning. Ordinary navigation does not redirect.
- History-password setup is optional and is not an additional voice-onboarding gate.
- There is no public/private configuration or separate cloud-processing approval.

## Retained platform details

macOS application discovery reads app bundles in the standard Applications
locations, keeps user-facing names and aliases, and supports the existing search
affordances. Applications elsewhere may require manual source identifiers.
Windows application discovery uses platform-provided notification/application
identity where available. Neither list proves every message can be captured.

Existing arbitrary playback does not seed the tracked audition milestone. Camera
preview, enrollment and verification remain distinct actions; granting camera
permission alone does not begin a continuous capture session.

## Verification boundary

The redesigned flow is source-only in the current pass. No UI rendering, tests,
provider connections, cameras or native permission prompts have been run.
Historical macOS onboarding tests apply to the older flow; they are not evidence
that this cross-platform redesign has passed.
