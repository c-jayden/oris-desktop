# ORIS Desktop

A macOS menu-bar utility that collects notifications, read-only IMAP mail and authenticated external events, then summarizes and speaks pending information when its owner is available. External agents can submit exact speech without summarization. Initial users are Jayden H and invited testers on Apple Silicon.

## Approved behavior

- Chinese application UI; English code and technical documentation.
- Single owner; local face detection and identity verification; keyboard activity is only a trigger, never proof of identity.
- Five-minute identity cache, immediate invalidation on observed absence/lock/other faces; private speech requires fresh verification. Camera failures block automatic speech but allow explicit local manual playback while unlocked.
- MiniMax only: speech-2.8-hd, Chinese (Mandarin)_Gentleman, speed1.2,pitch-1.
- Durable inbox and one player, five-second normal event batches, urgent and exact-speech jobs enter immediately without preempting current playback.
- Playback completion and user handling are independent. Failures and blocked states remain visible.
- Notifications require supported macOS adapters and permissions; IMAP uses new-message cursors and never changes read state. No raw camera images are stored.
- Local API default 127.0.0.1:17653, independently authenticated sources, optional LAN binding. Fixed user-configured scripts receive data on stdin; incoming text is never executed.
- Secrets may be provided using a gitignored .env or the macOS Keychain. No real account or camera validation during this implementation run.

## Interface

Operate-mode desktop application: Inbox, Playback history, Connections, Automations and Settings. Native window controls, persistent playback controls, clear reason for every held item. Neutral system light/dark themes, system/PingFang typography, purple pixel O status accent. Compact menu-bar controls, main window approximately1100×760.
