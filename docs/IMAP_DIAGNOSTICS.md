# IMAP worker failure investigation — October 15, 2026

## Observed on this Mac

- The saved mail endpoint is `imap.exmail.qq.com:993`; no account, password or
  mail content was printed during inspection.
- A certificate-validated TLS connection, server greeting and pre-authentication
  CAPABILITY request succeeded. A separate Rust native-tls probe also completed
  TLS and greeting successfully.
- The installed app's stdout/stderr point to `/dev/null`; its log files contained
  no panic report. The old JoinError mapping discarded whether a worker panicked
  or was cancelled, leaving only `IMAP worker ended unexpectedly`.
- The initial noninteractive Keychain read was denied. Following explicit user
  authorization, the diagnostic obtained the single saved credential in memory.
  LOGIN and read-only EXAMINE succeeded; no message bodies were fetched.
- Authenticated CAPABILITY returned tagged OK, but its untagged capability list
  ended with one ASCII space before CRLF. The pinned imap-proto 0.10.2 parser
  rejected that frame. Removing the trailing space made the exact same public
  capability response parse successfully. This occurred before and after EXAMINE;
  the pre-authentication response did not have this extra space.
- No password, account, or mail body was printed or exported by the diagnostic.
  Keychain ACLs and existing entries were not changed.

## Reproduced defects and fixes

The pinned imap 2.4.1 mailbox parser calls `unreachable!()` when EXAMINE receives
an untagged NO/BAD status. Such a status can be a warning while the tagged command
still succeeds, as specified in [RFC 3501 sections 7.1.2–7.1.3](https://datatracker.ietf.org/doc/html/rfc3501#section-7.1.2).
A scripted stream reproduces the upstream panic; the new mailbox parser
preserves metadata, handles warnings without panic,
rejects BYE/malformed responses, and continues using EXAMINE only.

A second fixture reproduces a failed read leaving a tagged response behind.
Sending LOGOUT then makes the library assert on a mismatched tag, masking the
original error. Failed sessions now close by dropping their connection; successful
session cleanup is guarded and cannot overwrite the operation result.

Errors distinguish DNS/TCP/TLS, server refusal, authentication refusal, protocol
failure, internal panic and task cancellation. Operational stages are retained in
the UI and logs. Raw server responses and panic payloads are never added to these
logs, because they can contain account or message data. Six regression tests
cover the reproduced defects, error classification, command injection, exact
trailing-space capability framing and preservation of FETCH/body bytes.

The transport now normalizes trailing ASCII spaces only on an untagged
CAPABILITY line while the outgoing command is CAPABILITY. It does not rewrite
mail content. The exact response passes both the capability and IDLE parsers in
fixtures, followed by a second correctly tagged command.

Real authentication and read-only EXAMINE are confirmed by the diagnostic.
The new packaged application has not been launched against the account; a
successful production connection test and subsequent collection remain manual
acceptance steps.

## Next user step

Quit the old ORIS via its tray/menu-bar Quit action, install/open the new build,
then click **Test** once on the existing mail source. Do not recreate the source
or re-enter the password just because the previous worker error appeared. If the
new file-based credential store reports a pending migration, explicitly migrate
the existing credential once, or enter its replacement in the editor.
The test performs authentication, EXAMINE, CAPABILITY and session cleanup; it does
not send mail, delete mail, fetch message bodies or mark messages as read.

If it fails, retain the new error category and stage. Logs are under `~/.oris/logs`.
The source card's persistent failure status remains available; switching pages
only dismisses obsolete operation toasts, not source state or logs.
