# Voice language filter verification — 2026-10-16

Final policy: **keep system voices with nonblank descriptions, in Chinese (including dialects) or English (any accent)**. Empty descriptions are removed, not retained. Earlier standard-Mandarin-only and US/UK-only restrictions are superseded.

## Actual catalog results

| Result | Count |
| --- | ---: |
| Complete system response | 303 |
| Retained Chinese voices, including dialects/accents | 34 |
| Retained English voices, all accents | 6 |
| Removed: no nonblank description | 40 |
| Removed: other or unclassified language | 223 |
| Total retained | 40 |

The complete system catalog was fetched once with the saved endpoint/key and `voice_type=system`. Only the public `system_voice` array was saved. No private voice request, synthesis, playback or configuration change occurred. All later analysis reused that response. The actual production language function was run against all 303 unique IDs; counts were not inferred from documentation.

## Deterministic rules

- A nonblank description is required first. A present field containing an empty array, null or whitespace does not qualify.
- Inspect anchored language namespaces in `voice_id`: `English_`, `Cantonese_`, `Chinese_`, and the structured `Chinese (<dialect>)_` form. English accents are never limited to US/UK.
- Known other-language namespaces are rejected even if a name or description happens to mention English or Chinese.
- IDs without a language namespace require an explicit language statement in metadata, such as `标准普通话`, `中文音色`, `英语音色`, `English voice`, or a language label. Known conflicting foreign-language descriptions and ambiguous/unknown records are excluded. Countries, character names, and the writing language of the description are not classification signals.
- There is no fixed voice-ID allowlist and no AI classification call. New voices using these language namespaces or explicit statements are handled on refresh without per-voice maintenance. Voices with no reliable language evidence remain hidden.

Evidence: [official system language table](https://platform.minimax.cn/docs/faq/system-voice-id), [official catalog reference](https://github.com/MiniMax-AI/skills/blob/main/skills/frontend-dev/references/minimax-voice-catalog.md), and the captured system response. The response has `voice_id`, `voice_name`, `description`, and `created_time`; it does not expose a separate language field.

## Examples

- `English_Diligent_Man` (Indian-accented English) and `English_Aussie_Bloke` are retained.
- `Chinese (Mandarin)_HK_Flight_Attendant`, northern/southern Chinese voices and Cantonese voices are retained.
- `Arrogant_Miss` and `Robot_Armor` are retained through their explicit Mandarin description, not guessed from their generic IDs.
- `male-qn-qingse` is removed because its actual description array is empty.
- Hindi, Indonesian, French, German and other foreign voices are excluded; Chinese-written descriptions do not make them Chinese voices.

## UI and external link

An excluded saved voice stays unchanged in configuration and receives a reselection message. It is not added back to the selectable options. All accepted choices still have description tooltips; left alignment, themes, inline refresh and automatic saving are preserved.

The API Key field now includes `MiniMax 控制台`, targeting exactly `https://platform.minimax.cn/console/plan`. A no-argument backend command opens that fixed destination with the OS default-browser mechanism. The URL never includes credentials. The click was verified with mocks; no account/login/purchase page was opened during acceptance.

## Retained entries

| Language | Voice name | Voice ID |
| --- | --- | --- |
| zh | 沉稳高管 | `Chinese (Mandarin)_Reliable_Executive` |
| zh | 新闻女声 | `Chinese (Mandarin)_News_Anchor` |
| zh | 傲娇御姐 | `Chinese (Mandarin)_Mature_Woman` |
| zh | 不羁青年 | `Chinese (Mandarin)_Unrestrained_Young_Man` |
| zh | 嚣张小姐 | `Arrogant_Miss` |
| zh | 机械战甲 | `Robot_Armor` |
| zh | 热心大婶 | `Chinese (Mandarin)_Kind-hearted_Antie` |
| zh | 港普空姐 | `Chinese (Mandarin)_HK_Flight_Attendant` |
| zh | 搞笑大爷 | `Chinese (Mandarin)_Humorous_Elder` |
| zh | 温润男声 | `Chinese (Mandarin)_Gentleman` |
| zh | 温暖闺蜜 | `Chinese (Mandarin)_Warm_Bestie` |
| zh | 播报男声 | `Chinese (Mandarin)_Male_Announcer` |
| zh | 甜美女声 | `Chinese (Mandarin)_Sweet_Lady` |
| zh | 南方小哥 | `Chinese (Mandarin)_Southern_Young_Man` |
| zh | 阅历姐姐 | `Chinese (Mandarin)_Wise_Women` |
| zh | 温润青年 | `Chinese (Mandarin)_Gentle_Youth` |
| zh | 温暖少女 | `Chinese (Mandarin)_Warm_Girl` |
| zh | 花甲奶奶 | `Chinese (Mandarin)_Kind-hearted_Elder` |
| zh | 憨憨萌兽 | `Chinese (Mandarin)_Cute_Spirit` |
| zh | 电台男主播 | `Chinese (Mandarin)_Radio_Host` |
| zh | 抒情男声 | `Chinese (Mandarin)_Lyrical_Voice` |
| zh | 率真弟弟 | `Chinese (Mandarin)_Straightforward_Boy` |
| zh | 真诚青年 | `Chinese (Mandarin)_Sincere_Adult` |
| zh | 温柔学姐 | `Chinese (Mandarin)_Gentle_Senior` |
| zh | 嘴硬竹马 | `Chinese (Mandarin)_Stubborn_Friend` |
| zh | 清脆少女 | `Chinese (Mandarin)_Crisp_Girl` |
| zh | 清澈邻家弟弟 | `Chinese (Mandarin)_Pure-hearted_Boy` |
| zh | 软软女孩 | `Chinese (Mandarin)_Soft_Girl` |
| zh | 专业女主持 | `Cantonese_ProfessionalHost（F)` |
| zh | 温柔女声 | `Cantonese_GentleLady` |
| zh | 专业男主持 | `Cantonese_ProfessionalHost（M)` |
| zh | 活泼男声 | `Cantonese_PlayfulMan` |
| zh | 可爱女孩 | `Cantonese_CuteGirl` |
| zh | 善良女声 | `Cantonese_KindWoman` |
| en | Trustworthy Man | `English_Trustworthy_Man` |
| en | Graceful Lady | `English_Graceful_Lady` |
| en | Aussie Bloke | `English_Aussie_Bloke` |
| en | Whispering girl | `English_Whispering_girl` |
| en | Diligent Man | `English_Diligent_Man` |
| en | Gentle-voiced man | `English_Gentle-voiced_man` |

## Verification and limits

- Frontend: 192 tests passed across 42 files; TypeScript, ESLint and whitespace checks passed.
- Backend: 166 regression tests passed; after the final language-rule/duplicate handling changes, all 5 voice-specific tests passed again.
- Synthetic cases cover new Chinese/Sichuan and English IDs, all English accents, description emptiness/whitespace, generic IDs with explicit language evidence, misleading country/person mentions, other-language namespaces, and duplicate rows where only a later row has a valid description.
- Browser acceptance used the captured 40 eligible records with mocked writes: the old empty-description value produced a reselection notice, remained unchanged, and did not appear among the 40 options. Indian and Australian English options remained available; explicit selection saved the corresponding ID. The console click called a mock and left the preview URL unchanged.
- Narrow 820 × 600 layout had no horizontal overflow; the API Key input and console link shared a row. Voice text remained left aligned and description tooltips remained available.
- No new private-voice request, TTS, playback, account login, purchase, installation, DMG or push occurred. The default-browser launch was verified through its fixed target and mock boundary, not by opening an account page. Future records without reliable language information remain excluded rather than guessed.

Files: `system-catalog.json` is the complete captured system array; `filter-results.json` contains counts, retained original objects and exclusion reasons. Both contain only public system-voice metadata, never credentials.
