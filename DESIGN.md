# ORIS Desktop interface

Operate-mode desktop utility for reviewing information and understanding why a
message is queued, speaking, held or failed. Chinese labels, actionable errors,
original-source context and independent handling/playback states.

## Visual system implemented in source

- System/PingFang sans; SFMono/Menlo for IDs and endpoint values.
- Light: white content, #f7f7f9 navigation, #25232b text, #7453bf accent.
- Dark: #1c1b1f content, #222125 navigation, #eeeaf3 text, #b19add accent.
- Semantic Tailwind v4 tokens, standard shadcn Radix controls and Lucide icons.
- Flat message rows and restrained dividers; detail pane becomes a sheet in a
  narrow window. Playback controls do not cover scrollable content.
- Code-native pixel O conveys verification/playback and respects reduced motion.
- A shared 17-by-17 pixel map gives the O a bright, dense right arc and a sparse
  left edge. The Dock uses a light rounded tile; the menu bar uses a separate
  transparent monochrome template with varying alpha. Do not use the avatar
  bitmap as the menu-bar icon.
- Native title-bar controls, persistent menu-bar behavior and explicit Quit.

## Verification boundary

The source implements the approved direction. No app or browser render was
launched in this implementation run, per user instruction. Actual WebKit
appearance, focus order and both themes still require runtime acceptance.
