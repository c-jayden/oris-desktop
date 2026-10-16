// Snapshot sources and archive bundles while reusing a release-only Cargo cache.
import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { spawnSync } from "node:child_process"
import { signingIdentity } from "./signing.mjs"

if (process.platform !== "darwin") throw new Error("This release entry point requires macOS.")
const root = fileURLToPath(new URL("../", import.meta.url))
const identity = signingIdentity()
const parent = path.join(root, ".release-builds")
fs.mkdirSync(parent, { recursive: true })
const cache = path.join(parent, "release-target")
const lock = path.join(parent, ".release-build.lock")
if (fs.existsSync(lock)) {
  const owner = Number(fs.readFileSync(lock, "utf8"))
  let alive = true
  try { process.kill(owner, 0) } catch (error) { if (error.code === "ESRCH") alive = false }
  if (alive || !Number.isSafeInteger(owner) || owner <= 0) throw new Error("Another release build owns the cache; inspect .release-build.lock before retrying.")
  fs.unlinkSync(lock)
}
fs.writeFileSync(lock, String(process.pid), { flag: "wx", mode: 0o600 })
try {
const output = fs.mkdtempSync(path.join(parent, "mac-"))
const source = path.join(output, "source")
fs.mkdirSync(source)
const listing = spawnSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], {
  cwd: root, encoding: "utf8",
})
if (listing.status !== 0) throw new Error("Could not enumerate working sources.")
for (const relative of new Set(listing.stdout.split("\0").filter(Boolean))) {
  if (relative.split("/").some(part => part === ".env" || (part.startsWith(".env.") && part !== ".env.example")))
    throw new Error("Refusing to package a tracked environment file.")
  const from = path.join(root, relative)
  if (!fs.existsSync(from)) continue
  if (!fs.lstatSync(from).isFile()) throw new Error(`Expected a regular source file: ${relative}`)
  const to = path.join(source, relative)
  fs.mkdirSync(path.dirname(to), { recursive: true })
  fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL)
}
fs.symlinkSync(path.join(root, "node_modules"), path.join(source, "node_modules"), "dir")
const architecture = process.arch === "arm64" ? "arm64" : "x86_64"
const prefix = path.join(root, `.native-build/opencv-${architecture}.prefix`)
if (fs.existsSync(prefix)) {
  fs.mkdirSync(path.join(source, ".native-build"), { recursive: true })
  fs.copyFileSync(prefix, path.join(source, `.native-build/opencv-${architecture}.prefix`))
}
const config = {
  productName: "ORIS",
  identifier: "com.jaydenh.oris.release",
  app: { windows: [{ label: "main", title: "ORIS", width: 1100, height: 760,
    minWidth: 820, minHeight: 600, resizable: true, fullscreen: false }] },
}
const env = { ...process.env, APPLE_SIGNING_IDENTITY: identity,
  ORIS_BUILD_ID: path.basename(output),
  CARGO_TARGET_DIR: cache,
  CARGO_PROFILE_RELEASE_LTO: "thin", CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "1",
  CARGO_PROFILE_RELEASE_STRIP: "symbols", CARGO_PROFILE_RELEASE_DEBUG: "0" }
console.log(`Isolated release workspace: ${output}`)
const result = spawnSync(process.execPath, [path.join(source, "scripts/tauri.mjs"), "build",
  "--features", "isolated-release", "--config", JSON.stringify(config)], {
  cwd: source, env, stdio: "inherit",
})
if (result.status !== 0) {
  process.exitCode = result.status ?? 1
} else {
  const artifacts = path.join(output, "artifacts")
  fs.cpSync(path.join(cache, "release/bundle"), artifacts, { recursive: true, errorOnExist: true, force: false, verbatimSymlinks: true })
  console.log(`Release artifacts: ${artifacts}`)
  console.log(`Reusable release-only cache: ${cache}`)
}
} finally {
  if (fs.existsSync(lock) && fs.readFileSync(lock, "utf8") === String(process.pid)) fs.unlinkSync(lock)
}
