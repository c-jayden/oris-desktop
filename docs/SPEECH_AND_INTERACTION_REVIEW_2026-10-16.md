# Speech and interaction review — 2026-10-16

## Acceptance checklist

- [x] Review all audible AI summary policies with an Astra Ultra subagent; fix source attribution in new speech, content-only classification, automatic original rendering, batching, and historical mail review.
- [x] Move the active underline continuously; animate dialog height changes; retain modal content through exit. Keep keyboard navigation, drafts, focus return, outside-click dismissal, and reduced motion.
- [x] Rename history management controls to `归档` / `删除` (`恢复` for archived records) and move them after the original message, above the explanatory footnote. Playback remains next to the spoken text.
- [x] Remove the visible `当前详情` label. Preserve background highlighting, `aria-current`, and separate batch-selection semantics without changing row geometry.
- [x] Acquire keyboard focus when shortcut capture starts; cancel before ancestor Escape handlers; preserve committed values on cancel, blur, or registration failure. Keep immediate field-scoped saving. Use a compact 32 px control with background, no resting border, and a visible focus outline. macOS guidance names Control/Command/Option; Windows guidance and capture require Ctrl or Alt.
- [x] Normalize spacing across every settings menu. Keep scrolling for long content and small windows.

## Speech findings and fixes

The old SMS workflow stored the channel and source in the visual title while sending only the analysis summary to speech. Source-aware rendering now happens when bare content becomes a new speech job, not in the TTS entry point. Complete AI briefings supply their own source context; explicit `/speak`, existing stored text, replay, and immutable evidence are not rewritten.

The common policy treats status changes, demands, allegations, payment claims, and legal threats as claims from a message. SMS signatures remain literal signatures, never authenticated organizations. Unnamed numeric senders use their supplied number; alphanumeric senders are described as sender identifiers. SMS summary inputs explicitly distinguish unverified source labels and signatures. Notification application identifiers are no longer used as conversation identifiers: sharing an application cannot establish a shared conversation.

Mail classification summaries are content-only, avoiding duplicate sender/subject openings. Historical review uses the original email date where parseable and keeps relative deadlines in their original time context. Unreadable body placeholders are described as unavailable content, not quoted as the sender's words. Automatic source rendering preserves original qualifying phrases and stays within the 10,000-character speech limit, with an explicit truncation notice and intact stored originals.

Final Astra review caught two regressions before delivery: raw mail subjects could reintroduce verification codes into safe notices, and source prefixes could exceed the provider text limit. Live code-related notices now omit subjects, and both single and joined automatic renderers are bounded. The non-macOS code fallback also avoids a shadowed function name.

### Synthetic wording examples

These are desired outputs / deterministic renderer examples, not measured live-model responses. The brand signature exists only in the synthetic fixture.

| Case | Before | After |
| --- | --- | --- |
| SMS claim | 通知称你已逾期，需在24小时内还款。 | 你收到一条署名【花呗】的短信，里面说：账户已逾期，要求24小时内还款，还提到可能诉讼。 |
| Service notice | 账户已激活。 | 你收到一条署名【服务通知】的短信，里面说：账户已激活。 |
| Email request | Alice 的《报价》：请回复报价。 | Alice 的《报价》邮件里说：希望回复报价。 |
| Historical deadline | 邮件中要求的截止时间是明天。 | 在2026年10月01日的历史邮件中，Alice 的《报价》邮件里说：希望回复报价。这封邮件当时给出的期限是“明天”。 |
| Unavailable email body | 邮件里说：[No readable text body…] | 收到 Alice 的《报价》邮件，正文暂不可用，请查看原邮件。 |
| Codex webhook | 项目已完成。 | Codex 这一轮处理结束了，可以回去查看结果。 |

## Interaction evidence

Browser preview uses synthetic data only; native APIs remain disconnected. Temporary in-page fixtures were removed by reload, and the preview tab was closed.

- Tested at 1180 × 780 and 820 × 600. Both source and automation editors were exercised. Tab switches preserved draft input; repeated open/switch/Escape cycles returned focus to the launcher. Outside-click dismissal also returned focus.
- Frame samples showed the automation dialog height progressing through 491.7, 520.6, 547.2, 558.5, and 561.0 px. The underline moved continuously toward its 71 px target. Exit samples retained `data-state=closed` through approximately 162 ms and detached around 177 ms.
- At 820 × 600, the mail dialog stayed within x=158–662 and y≈31–569, with its footer visible and no horizontal overflow. Long forms retain internal scrolling.
- Reduced motion uses no underline transition, no height animation, and a 1 ms opacity lifecycle. Switching the preference during exit was explicitly checked and fixed so the global reduced-motion rule cannot strand a closed dialog.
- Short and long synthetic history rows remained 73.296875 px high, at identical y coordinates before and after selection in both tested viewports. No replacement visible badge was introduced.
- Real browser keyboard input after clicking capture reached the focused button. A synthetic save displayed `Control+Shift+K`; Escape preserved the saved binding. The unmodified browser preview correctly rejects native saves. Automated tests cover field-scoped payloads, cancellation before parent handlers, blur, duplicate/failure behavior, and platform guidance.
- Settings separator margins changed from 28 to 20 px; description margins from 24 to 16 px; field groups from 20 to 16 px; footer spacing from 24 to 16 px. Heading/description groups now own a single 6 px gap, avoiding accumulated margins and flex gaps. Connection highlighting no longer adds 14 px of vertical padding to normal layout.
- All six settings menus were inspected at both sizes. At 1180 × 780, the presence, quiet-rules and AI sections fit the 580 px content area; longer general, voice and access pages still scroll. At 820 × 600, all settings sections had equal client and scroll widths, preserving necessary vertical scrolling without horizontal overflow.

## Verification and limits

Passed: TypeScript checking, ESLint, 151 frontend tests across 36 files, 156 backend synthetic tests, and `git diff --check`. Backend tests used the signed runner with `isolated-release`. The design detector reported only layout-animation warnings: existing sidebar transitions and the deliberately bounded underline width transition. No dependency was added.

This pass does not claim live model adherence, natural TTS delivery, OS-wide shortcut registration, real notification/mail/SMS receipt, Windows runtime acceptance, or a new installed/released application. No real credentials, messages, clipboard values, provider calls, or speech playback were used. Previously saved speech retains its previous wording.

## Screenshots

- [History detail](verification-2026-10-16-refinements/history-detail.png)
- [Mail dialog at 820 × 600](verification-2026-10-16-refinements/mail-dialog.png)
- [Compact shortcut settings](verification-2026-10-16-refinements/compact-settings.png)
