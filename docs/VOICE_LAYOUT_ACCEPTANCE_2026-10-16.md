# Voice layout and system voice selection — 2026-10-16

## Completed changes

- Place `刷新音色` beside its dropdown. Normal controls share a 28 px height with an 8 px gap; loading/disabled states do not move the action. Long selected names wrap rather than disappear. Error and loading messages remain below the row.
- Review settings, connection forms, application picking and mail-review controls for equivalent associations. Move camera-device refresh beside the camera dropdown. Keep preview start/stop separate. Network-address copy and mail-result refresh were already adjacent to their relevant content; failure-recovery and whole-configuration tests remain independent.
- Replace the inline audition disclosure with a right-side drawer containing the text, queue action, status and recovery controls. A single controlled Sheet root switches between parameters and audition, preventing stacked drawers. Closing returns focus to the correct launcher and preserves audition text. Pending/unconfirmed settings still prevent audition.
- Add the requested concise subtitle: `语音合成由 MiniMax 提供。`
- Change voice discovery to POST `{"voice_type":"system"}`. Ignore other response categories and provide no type switch. Preserve an existing non-listed voice as a compatibility value without exposing a manual ID input.
- Show only names in normal voice options. Missing names use a neutral unnamed label; an old non-listed selection has a compatibility label. Keep IDs internal.
- Preserve descriptions as arrays. Nonempty descriptions appear as separate tooltip paragraphs on hover or keyboard focus. Empty descriptions create no tooltip. The voice-specific composition leaves other dropdowns unchanged.

## Verification

- 187 frontend tests passed across 41 files; TypeScript, ESLint and `git diff --check` passed.
- Four targeted backend voice tests passed, including a local HTTP assertion for bearer authorization and the exact `system` payload, configured-region/proxy preservation, system-only parsing, array descriptions and error/empty handling. No repeat live account query was used to validate the changed request type.
- Real browser rendering inspected at 1100 × 760 and 820 × 600. Voice and camera refresh rows align at 28 px for normal labels. Long voice names wrap to two lines without horizontal overflow. Loading disables both voice controls; a failed refresh preserves the chosen voice and leaves retry available.
- Audition and parameter drawers were opened/closed in sequence; only one dialog existed. Escape returned focus to the correct launcher. Audition text survived close/reopen. At 820 × 600 the 560 px drawer and footer stayed within the viewport.
- Hover and keyboard focus displayed both synthetic description entries. Focus stayed on the option. Moving to an empty-description option removed the tooltip. A 42-option synthetic list scrolled to its final item with End and cleared the old tooltip.
- Tooltip placement flipped to the available side and remained inside the 820 × 600 viewport. Final review caught a tooltip intercepting an adjacent option; an explicit noninteractive pointer style now overrides the primitive layer's default. Clicking an adjacent option while the tooltip is open was reverified successfully.
- An initial synthetic camera fixture incorrectly duplicated the reserved default ID. The fixture was corrected; final browser logs were clear. Temporary fixtures were removed.

## Explicitly authorized live read

One actual MiniMax voice-list HTTP request succeeded using the saved endpoint and backend-held key. It used the then-authorized `all` payload, before the user narrowed the product requirement to `system`. No subsequent live query was made. The original object was selected from `system_voice`, not from private cloned/generated voices:

```json
{
  "created_time": "1970-01-01",
  "description": [],
  "voice_id": "male-qn-qingse",
  "voice_name": "青涩青年音色"
}
```

The date is exactly the service value; it is not interpreted as an actual creation date. The object plus array name is saved at the user-requested `outputs/ORIS-voice-sample.json`. Only that public system object was exported; no key or complete account response was logged or saved.

The read-only helper used the project's cached Rust HTTP/config parsing dependencies and the same saved-file/environment precedence and HTTPS/no-redirect safeguards. It did not launch ORIS, modify configuration or credentials, activate voices, call synthesis or play audio.

## Delivery boundary

Code is committed without push. No DMG, installation, real audition, paid TTS or real camera operation was performed. Screenshots use synthetic voice/device records and do not claim to show the user's live account list. The previous acceptance report describes an earlier scope; this document supersedes its `all`/cloned/generated voice-selection requirement.

- [Voice row](verification-2026-10-16-voice-layout/voice-inline.png)
- [Audition drawer](verification-2026-10-16-voice-layout/audition-drawer.png)
- [Voice description tooltip](verification-2026-10-16-voice-layout/voice-tooltip.png)
