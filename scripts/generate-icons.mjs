// Build app and menu-bar icons from the same pixel map used by React.
import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { execFileSync } from "node:child_process"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..")
const mark = JSON.parse(
  fs.readFileSync(path.join(root, "src/assets/oris-mark.json"), "utf8")
)
const size = mark.rows.length * mark.pitch
if (
  !mark.rows.every(
    (row) => row.length === mark.rows.length && /^[.1-9]+$/.test(row)
  )
) {
  throw new Error(
    "The pixel map must be square and contain only dots or digits 1–9."
  )
}
const cells = mark.rows.flatMap((row, y) =>
  [...row].flatMap((value, x) =>
    value === "." ? [] : [{ x, y, value: Number(value) }]
  )
)

// The menu bar uses white RGB and varying alpha. macOS chooses the display color.
function pixels(monochrome, pending = false) {
  return cells
    .map(({ x, y, value }) => {
      const amount = (value - 1) / 8
      const color = monochrome
        ? "#ffffff"
        : pending
          ? `rgb(${Math.round(170 + 57 * amount)},${Math.round(83 + 111 * amount)},${Math.round(229 + 26 * amount)})`
          : `rgb(${Math.round(73 + 74 * amount)},${Math.round(37 + 41 * amount)},${Math.round(130 + 85 * amount)})`
      const opacity = (0.22 + value * 0.085).toFixed(3)
      return `<rect x="${x * mark.pitch}" y="${y * mark.pitch}" width="${mark.pixel}" height="${mark.pixel}" fill="${color}" opacity="${opacity}"/>`
    })
    .join("\n")
}
const source = path.join(root, "src-tauri/icons/source")
fs.mkdirSync(source, { recursive: true })
const appSvg = `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
<rect x="64" y="64" width="896" height="896" rx="200" fill="#f4f1f9" stroke="#ded7ea" stroke-width="3"/>
<g transform="translate(144 144) scale(${736 / size})">${pixels(false)}</g>
</svg>\n`
const traySvg = `<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72" viewBox="0 0 ${size} ${size}">${pixels(true)}</svg>\n`
fs.writeFileSync(path.join(source, "app.svg"), appSvg)
fs.writeFileSync(path.join(source, "tray.svg"), traySvg)
// The official CLI creates PNG/ICNS/ICO files; no avatar bitmap is resized here.
if (!process.argv.includes("--tray-only"))
  execFileSync(
    "pnpm",
    [
      "exec",
      "tauri",
      "icon",
      path.join(source, "app.svg"),
      "--output",
      path.join(root, "src-tauri/icons"),
    ],
    { cwd: root, stdio: "inherit" }
  )
execFileSync(
  "pnpm",
  [
    "exec",
    "tauri",
    "icon",
    path.join(source, "tray.svg"),
    "--output",
    path.join(root, "src-tauri/icons/tray"),
    "--png",
    "36",
    "--png",
    "72",
  ],
  { cwd: root, stdio: "inherit" }
)

// Color icons must not be macOS templates, or the system removes the purple.
fs.writeFileSync(
  path.join(source, "tray-pending.svg"),
  `<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72" viewBox="0 0 ${size} ${size}">${pixels(false, true)}</svg>\n`
)
execFileSync(
  "pnpm",
  [
    "exec",
    "tauri",
    "icon",
    path.join(source, "tray-pending.svg"),
    "--output",
    path.join(root, "src-tauri/icons/tray-pending"),
    "--png",
    "36",
    "--png",
    "72",
  ],
  { cwd: root, stdio: "inherit" }
)
