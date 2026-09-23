# ORIS icons

The approved avatar is a visual reference. These icons are redrawn from a shared
17-by-17 pixel map; they do not contain the avatar's black background.

- `src/assets/oris-mark.json` defines the shared shape and pixel brightness.
- React `PixelCore` draws the ring in purple, with a bright right arc and scattered left edge.
- `source/app.svg` gives the Dock icon a light rounded tile and transparent outer margin.
- `source/tray.svg` has white pixels with varying alpha on a transparent background.
- `tray/36x36.png` is embedded as a macOS template image. The system uses its alpha
  to choose a suitable menu-bar color; it is not the application icon.

Run `pnpm icons:generate` after changing the pixel map. The Node script writes
the SVG sources and calls the official Tauri icon generator for PNG/ICNS/ICO sizes.
The app does not need the generator at runtime. Dock and tray changes require
rebuilding/reopening the native application; React changes support hot reload.

`original-prompt.md` preserves the earlier avatar's generation prompt as history.
