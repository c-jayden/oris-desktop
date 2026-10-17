# Application language acceptance

## Result and boundaries

The existing persisted `output_language` preference now controls the complete application-owned interface, generated-summary target language, and compatible voice choices. Chinese remains the default for older settings. The shared selector is available in General and Voice, saves a narrow patch, and retains failed drafts for retry. A successful save updates existing React views, tray copy, and native code-panel labels without remounting forms or restarting ORIS.

English copy is centralized in `src/locales/en.json`; Chinese source copy serves as its stable lookup key. Interpolation preserves supplied names, paths, identifiers, and original text. Plural selection and calendar/time formatting follow the application language. Explicit status/error boundaries translate known backend diagnostics, including nested application errors. Unknown third-party diagnostic details remain literal rather than being guessed or rewritten.

No message body, email subject, user-defined source/rule name, credential, pronunciation entry, path, protocol ID, or stored original evidence is translated in place. Voice proper names remain provider-owned. Historical AI content retains its recorded generation language; the previously implemented language/provenance gates still control speech and replay.

## Coverage inventory

| Surface | Included application copy | Verification |
| --- | --- | --- |
| App shell and playback | Navigation, page headings, sidebar, tooltips, accessibility names, playback and presence states | Chinese/English browser rendering; existing component regressions |
| Onboarding and client lock | Setup steps, guidance, password controls, locked-state boundaries | English onboarding and both locked interfaces rendered; private content absent while locked |
| Queue and history | Filters, counts, selection, bulk actions, details, generated titles, original-content labels, empty/error states | Browser rendering with synthetic user content and nested backend errors; targeted regressions |
| Connections | Notification, IMAP, SMS and external-request tabs; source editors, credential hints, filters, tokens and connection errors | All four tabs and mailbox editor tabs rendered; connection tests |
| Email review | Date picker, accessible dates, ranges, result categories, progress, retry/replay controls and body-load errors | English calendar and review rendered; range values remain ISO protocol values |
| Automations | Lists, trigger labels, editor tabs, fixed arguments, execution history and confirmation dialogs | Browser rendering and existing tests; custom names and command output remain literal |
| General settings | Language, preferred name, theme, autostart, API, shortcuts and first-run controls | Immediate language switching with an unsaved name draft; narrow and wide rendering |
| Voice settings | Voice discovery guidance, parameters, pronunciation editor, audition, save/test/error states | Browser drawer rendering and language/draft regression tests; no provider calls |
| Presence and interruptions | Modes, devices, camera/identity guidance, meeting protection and quiet hours | English browser rendering and existing regressions |
| AI and access/data | Provider setup, data-use text, permissions, credential restoration, retention and history deletion | English browser rendering; privacy/settings tests |
| Shared controls | Dialog/sheet close actions, confirmations, toast messages, fields, selects and tooltips | Source inventory plus rendered representative dialogs and notices |
| Tray and native prompts | Menu items, queue tooltip, script chooser title, startup failure explanation | Rust language catalog test and macOS compilation; Windows chooser ABI updated in source |
| Native verification-code panel | Header, copy/retry status, close/accessibility labels, pending count and SMS purpose | Off-screen AppKit fixture in both languages, fake clipboard only; live language refresh does not copy again |
| OS permission dialogs | Localized camera-usage resources for English and Simplified Chinese | Plist/string validation; dialog language is chosen by the OS, not the in-app preference |

## Verification evidence

- Earlier complete regression at the implemented application-language checkpoint: **201 frontend tests** and **175 Rust library tests** passed, with one worker/job.
- The final changed-surface regression passed **65 tests across 9 files**, covering localization, workspace state, the shared language selector, voice settings, client password settings, General/privacy settings, Connections and Inbox.
- TypeScript typecheck passed. The complete ESLint pass reported one `prefer-const` issue in a new test; it was corrected and that file plus the copy-audit script were checked again.
- `scripts/audit-i18n.mjs` parses frontend source, checks explicit localization calls and template indexes, and reports untranslated literals for review. Its final result is **75 source files, 994 localization calls, 1,616 catalog entries, zero failures**. Deliberate exceptions are the bilingual language self-name, configuration/user-data defaults, replay protocol markers and unchanged code examples. This complements, rather than replaces, the surface review above.
- The native AppKit fixture compiled and passed rendering geometry, clipboard failure/retry, queue/deduplication, expiry/lock guards, Chinese/English labels, literal original subject/source, and no extra clipboard write on language change. All clipboard operations used its fake clipboard; no actual code or clipboard was accessed.
- Both themes and representative 760 px / 1280 px layouts were inspected. English controls wrap and grow; the narrow layout showed no document-level horizontal overflow.

Selected evidence:

- [English narrow settings](verification-2026-10-17-i18n/en-general-narrow.png)
- [Chinese settings with retained draft](verification-2026-10-17-i18n/zh-general.png)
- [English lock](verification-2026-10-17-i18n/en-lock.png), [Chinese lock](verification-2026-10-17-i18n/zh-lock.png)
- [English native panel](verification-2026-10-17-i18n/native-code-alert-en.png), [Chinese native panel](verification-2026-10-17-i18n/native-code-alert-zh.png), [English retry state](verification-2026-10-17-i18n/native-code-alert-en-retry.png)

## Actual limitations and cleanup

Windows native source was updated but was not built or run on Windows in this macOS session. Packaging and installation were intentionally not performed, so the localized permission resources have source/format validation, not installed-package acceptance. Before preferences can be loaded, startup failures use an explicit bilingual fallback and retain the original diagnostic; no saved language can be trusted if configuration loading itself fails.

Browser acceptance used mocked local state and synthetic content. No real mailbox, AI summary request, TTS generation/playback, credential mutation, or application installation was involved. The temporary preview files, server, browser tab and viewport override are removed after acceptance. No new dependency or review subagent was used.
