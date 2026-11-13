# ORIS Desktop

ORIS is Jayden H's personal assistant. This desktop client gives that assistant a
voice: it receives what the assistant wants to say, collects selected application
notifications and new mail, and speaks when the user is available. It is a desktop
endpoint for the assistant, not a second task manager or a replacement agent.

The source targets macOS on Apple Silicon and Windows 11 x64. The Windows adapters
and September 26 product changes have not been compiled, launched or accepted on
a real device during this implementation pass.

## Approved behavior

- Chinese UI; English code and technical documentation.
- Recent keyboard or mouse activity is the primary presence signal. The user
  chooses an idle threshold, default 120 seconds. Without camera assistance,
  exceeding it means away; new activity means returned.
- Camera assistance is optional. At that same threshold, a local owner check can
  establish continued presence and postpone the next check by that interval.
  Recent input does not require a camera check. Camera failure leaves activity
  and explicit manual playback available. The old identity-cache timer is not a
  separate playback policy.
- Manual mode disables automatic delivery. A local play action or "Check messages
  and speak" applies only to the selected job or captured batch.
- Notification sources support optional sender-only announcements. Their bodies
  remain local and viewable, but are excluded from AI processing and speech,
  including explicit original playback and stale replays. Legacy sensitivity
  fields remain normalized to normal; sender-only is an explicit source option.
- Receive and save messages while away, muted or history-locked. System lock and
  sleep stop sound. Mute stops current sound and preserves unfinished work.
- Return or unmute produces a briefing of accumulated event messages. Exact
  `/v1/speak` requests remain verbatim and are never included in an AI summary.
  Briefings retain links to originals and consume them only after playback.
- Missing or failed summaries leave messages pending for retry. Never
  automatically fall back to reading the original message. Explicit original
  playback is a separate local user action.
- MiniMax defaults: `speech-2.8-hd`, `Chinese (Mandarin)_Gentleman`, speed
  `1.2`, pitch `-1`. Summaries use the configured compatible AI endpoint.
- Notification bursts debounce for 30 seconds by default, independently per app
  and identifiable sender. The main list contains one batch, with chronological
  original messages inside it. At return, eligible waiting event records including
  notifications form one chronological briefing, reusing prepared source summaries
  and locally generated sender-only announcements. Failed members remain available
  for explicit retry; exact speech/reminder requests retain their original rules.
  A return briefing contains up to 50 waiting records; long speech can use the
  existing resumable audio segments. At startup or a speech-policy change, outstanding
  notifications are consolidated per app and sender regardless of burst timing.
  Original events and receipt idempotency are preserved; completed, handled,
  archived, or successfully played messages are excluded. Unsuccessful playback
  attempts remain linked to the merged batch. Unknown senders remain
  separate. Batches retain the existing 20-event / 10,000-character limits.
- A durable queue feeds one player. Normal live events use a five-second merge
  window per source/conversation. Urgent and exact-speech requests enqueue
  immediately without cutting off current playback.
- Playback completion is distinct from business handling. The main view focuses
  on waiting speech; optional handling does not turn every notification into a task.
- Optional password protection guards history and client configuration, not
  automatic speech. An enrolled owner's explicit camera check can also unlock
  the client. Closing the window, leaving or locking the system relocks protected
  history. Camera recognition is a convenience check, not liveness authentication.
- Global shortcuts can check enabled sources and speak a fixed batch, or toggle
  mute. Refreshing does not reset mail cursors or replay completed jobs.
  Push sources remain push sources; checking them cannot pull remote messages.

## Reminder plans

- Manual and natural-language AI drafts use one schedule model: once, daily clock
  times in an IANA timezone, or a fixed minute interval; optional count/end time.
- The configured AI turns submitted natural language into a readable draft,
  asking for unclear clock times such as breakfast. Confirmation creates plans;
  drafting alone never writes them. Authenticated HTTP clients may still create
  atomic JSON batches directly.
- Plans and occurrences are separate. Snooze affects one occurrence; pausing and
  cancelling a plan affect future occurrences. Counts represent reminders, never
  medical inventory or proof of an action performed.
- Development preview must use its own dataset and never replace the installed
  app or import production credentials without a new instruction.

## Inputs and boundaries

The authenticated API, read-only IMAP and selected system notifications are
independent inputs. Permissions belong to the feature that needs them; missing
camera or notification access must not block the workspace or API ingestion.
Windows notification listening additionally requires package identity, the
notification capability declaration and OS consent. Other features remain usable
without that identity package. Neither platform promises access to every
application's internal message history.

Keep source-scoped tokens, idempotency, expiry, visible failures and original
message links. Fixed user-chosen scripts remain optional integration hooks; they
are not the personal assistant's planning or execution engine. No raw camera
images are stored. Credentials use environment configuration or the relevant
platform secret store.

## Delivery boundary

The current reminder refinement is an isolated native development preview only.
Do not replace the installed ORIS app or write back to its real data, credentials,
external schedules or medication plans. The user explicitly authorized copying
the production data and credentials into an independent development profile and
unmuting that copy. Keep original runtime/installation bindings out of the clone.
Updating the formal installation requires
a later explicit instruction. Public release and Windows native acceptance remain
separate work.
