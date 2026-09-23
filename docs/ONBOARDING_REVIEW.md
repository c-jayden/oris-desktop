# Onboarding review

## Implemented

- After permissions, setup is ordered as identity, voice, sources, and audition. Stable step IDs keep guided return behavior independent of display order.

- Voice setup requires a successful MiniMax test of the saved configuration. A hash ties the result to that configuration and credential; secrets are not stored in the test record.
- Notifications, IMAP, and external applications use the same source tabs and one shared Add action. Only one source type is needed.
- Notification sources use a searchable local application list. The Chinese UI reads app-provided Chinese names explicitly and retains English aliases. Search accepts names, full pinyin and initials. Selection supplies the name and bundle ID. Optional rules and a manual fallback are in More Settings.
- Adding an enabled notification source enables notification collection. Duplicate application sources are rejected.
- IMAP supports direct Keychain credentials or an environment variable; the environment field is not required for direct entry. A successful connection test is required for setup completion.
- The identity step checks enrollment and enabled presence detection, not the short-lived identity token.
- Auditions have a dedicated command and tracked job ID, with visible waiting reasons, manual playback confirmation, retry, and stop controls.
- Only the tracked audition can complete the speech milestone. The milestone survives history cleanup.
- A configuration visit opened by a setup step returns to the inbox guide after that step completes. Manual navigation does not redirect. Revisiting a completed step waits for a new relevant successful action. One-time token dialogs must close before returning. Configuration pages do not repeat the onboarding navigation bar.
- Dialog fields shrink within their container; horizontal scrolling is removed while vertical access remains.

## Acceptance boundaries

- Existing arbitrary playback records are not migrated into an audition milestone. Users without the new evidence must test the saved voice configuration and finish one audition.
- Application discovery reads /Applications, /System/Applications, and ~/Applications. Icons come from the local app bundles. Embedded helpers, hidden packages, background-only services, and unresolved notification IDs are excluded. Menu-bar apps remain selectable. Apps stored elsewhere may need the manual fallback.
- Selecting an application does not prove macOS can deliver all of its notifications. Capture availability remains separately reported.
- An external source is ready when its token exists and the local server is running. A real external delivery is not required to finish setup; the UI does not claim such a delivery occurred.
- Provider tests and real notification delivery still require manual acceptance on the user's configured installation. Automated checks use fixtures and do not contact the user's providers.

No unresolved product decision blocks these changes.
