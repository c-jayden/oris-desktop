# Tooltip theme and voice alignment acceptance — 2026-10-16

## Changes and review coverage

The shared tooltip previously used foreground as its surface and background as its text, reversing the application's palette. It now uses `popover`, `popover-foreground` and `border`; the arrow uses the matching surface and border tokens. No literal light/dark color is introduced in the component.

All tooltip usages were reviewed: collapsed navigation, compact presence controls, icon buttons and disabled wrappers, AI configuration help, mail-review status/details, input-group actions, and voice-description tooltips. Two native `title` hints (expanded presence and mail-review errors) were migrated to the same shared tooltip, with keyboard-focusable triggers. No remaining native title-based hint was found in application JSX; `InfoSheet` title props are headings rather than tooltips.

ThemeProvider already applies the effective `.dark` class to `document.documentElement`. Body-mounted portals therefore inherit the correct tokens without changing the portal container or duplicating theme state. Runtime explicit-theme changes and system preference changes keep using the existing provider listener.

Only the voice dropdown trigger receives left text alignment. The selected-value flex layout and right-hand arrow remain intact; menu item labels and tooltip/selection behavior are unchanged.

## Verification

- **189 frontend tests passed across 42 files**, plus TypeScript, ESLint and `git diff --check`.
- Added tests cover explicit runtime themes, system-follow behavior, app overrides, and tooltip content mounted outside the provider's DOM subtree.
- Browser inspection checked standard button tooltips and the voice-description tooltip in both themes. The generic tooltip stayed mounted while the effective theme changed; the portal node identity was unchanged.
- Measured colors:

| Mode | Surface | Text | Border / arrow outline | Text contrast |
| --- | --- | --- | --- | --- |
| Light | `rgb(255,255,255)` | `rgb(37,35,43)` | `rgb(232,231,237)` | 15.51:1 |
| Dark | `rgb(41,39,47)` | `rgb(238,234,243)` | `rgb(54,51,60)` | 12.42:1 |

System-light and system-dark produced the same respective surface/text values. Arrow fill matched the tooltip surface in each mode. The voice-description tooltip retained `pointer-events: none` and focus remained on its option.

Short names, a long two-line name, an unlisted saved value and the loading/disabled state all computed `text-align: left`. A 380 px control-layout stress test wrapped the long name within the trigger with no horizontal overflow; the arrow remained on the right. This is a component stress test, not a change to the desktop app's minimum window size.

Temporary fixtures were removed, the original browser theme preference and viewport/media emulation were restored, and the preview was closed. No backend, account, credentials, audio generation, installation, DMG or push was involved.

- [Light tooltip](verification-2026-10-16-tooltip-theme/light.png)
- [Dark tooltip](verification-2026-10-16-tooltip-theme/dark.png)
