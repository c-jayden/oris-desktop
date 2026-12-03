// Snapshot sources and archive bundles using the shared bounded Cargo policy.
import fs from "node:fs"
import path from "node:path"
import { fileURLToPath } from "node:url"
import { spawnSync } from "node:child_process"
import { createHash } from "node:crypto"
import { signingIdentity } from "./signing.mjs"

if (process.platform !== "darwin")
  throw new Error("This release entry point requires macOS.")
const root = fileURLToPath(new URL("../", import.meta.url))
const identity = signingIdentity()
function buildPolicy() {
  const policy = spawnSync(
    "python3",
    [path.join(root, "scripts/build_policy.py")],
    {
      cwd: root,
      encoding: "utf8",
    }
  )
  if (policy.status !== 0)
    throw new Error(
      policy.stderr?.trim() || "Could not verify build resource policy."
    )
  const parsed = JSON.parse(policy.stdout)
  // Release builds use thin LTO and do not benefit from incremental cache on disk.
  parsed.CARGO_INCREMENTAL = "0"
  return parsed
}
const buildEnvironment = buildPolicy()
const parent = path.join(root, ".release-builds")
fs.mkdirSync(parent, { recursive: true })
const cache = path.join(root, "src-tauri/target")
const boundedJobs = Number(buildEnvironment.CARGO_BUILD_JOBS)
if (
  buildEnvironment.CARGO_TARGET_DIR !== cache ||
  !Number.isInteger(boundedJobs) ||
  boundedJobs < 1 ||
  boundedJobs > 8
)
  throw new Error(
    "Release builds require the shared bounded Cargo policy (1..=8 jobs)."
  )
// Serialize release builds because their source snapshots share one Cargo output directory.
const lock = path.join(parent, ".release-build.lock")
if (fs.existsSync(lock)) {
  const owner = Number(fs.readFileSync(lock, "utf8"))
  let alive = true
  try {
    process.kill(owner, 0)
  } catch (error) {
    if (error.code === "ESRCH") alive = false
  }
  if (alive || !Number.isSafeInteger(owner) || owner <= 0)
    throw new Error(
      "Another release build owns the cache; inspect .release-build.lock before retrying."
    )
  fs.unlinkSync(lock)
}
fs.writeFileSync(lock, String(process.pid), { flag: "wx", mode: 0o600 })
try {
  const output = fs.mkdtempSync(path.join(parent, "mac-"))
  const source = path.join(output, "source")
  fs.mkdirSync(source)
  const listing = spawnSync(
    "git",
    ["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
    {
      cwd: root,
      encoding: "utf8",
    }
  )
  if (listing.status !== 0)
    throw new Error("Could not enumerate working sources.")
  for (const relative of new Set(listing.stdout.split("\0").filter(Boolean))) {
    if (
      relative
        .split("/")
        .some(
          (part) =>
            part === ".env" ||
            (part.startsWith(".env.") && part !== ".env.example")
        )
    )
      throw new Error("Refusing to package a tracked environment file.")
    const from = path.join(root, relative)
    if (!fs.existsSync(from)) continue
    if (!fs.lstatSync(from).isFile())
      throw new Error(`Expected a regular source file: ${relative}`)
    const to = path.join(source, relative)
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL)
  }
  fs.symlinkSync(
    path.join(root, "node_modules"),
    path.join(source, "node_modules"),
    "dir"
  )
  const architecture = process.arch === "arm64" ? "arm64" : "x86_64"
  const prefix = path.join(root, `.native-build/opencv-${architecture}.prefix`)
  if (fs.existsSync(prefix)) {
    fs.mkdirSync(path.join(source, ".native-build"), { recursive: true })
    fs.copyFileSync(
      prefix,
      path.join(source, `.native-build/opencv-${architecture}.prefix`)
    )
  }
  const config = {
    productName: "ORISClient",
    identifier: "com.jaydenh.oris.release.client",
    app: {
      windows: [
        {
          label: "main",
          title: "ORIS",
          width: 1100,
          height: 760,
          minWidth: 820,
          minHeight: 600,
          resizable: true,
          fullscreen: false,
        },
      ],
    },
  }
  const env = {
    ...process.env,
    ...buildEnvironment,
    APPLE_SIGNING_IDENTITY: identity,
    ORIS_BUILD_ID: path.basename(output),
    CARGO_TARGET_DIR: cache,
    CARGO_PROFILE_RELEASE_LTO: "thin",
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS: "16",
    CARGO_PROFILE_RELEASE_STRIP: "symbols",
    CARGO_PROFILE_RELEASE_DEBUG: "0",
  }
  // This entry point signs with an existing identity only. Inherited Tauri
  // notarization/certificate-import options must not turn a local build into an
  // upload or keychain mutation without a separate authorized workflow.
  for (const name of Object.keys(env))
    if (name.startsWith("APPLE_") && name !== "APPLE_SIGNING_IDENTITY")
      delete env[name]
  console.log(`Isolated release workspace: ${output}`)
  const result = spawnSync(
    process.execPath,
    [
      path.join(source, "scripts/tauri.mjs"),
      "build",
      "--features",
      "isolated-release",
      "--bundles",
      "app",
      "--config",
      JSON.stringify(config),
    ],
    {
      cwd: source,
      env,
      stdio: "inherit",
    }
  )
  if (result.status !== 0) {
    process.exitCode = result.status ?? 1
  } else {
    // The final package is the deliverable. Keep the intermediate GUI out of
    // Spotlight too, without changing its signature or discarding build evidence.
    const clientDirectory = path.join(output, "client.noindex")
    fs.mkdirSync(clientDirectory)
    const clientApp = path.join(clientDirectory, "ORISClient.app")
    fs.renameSync(
      path.join(cache, "release/bundle/macos/ORISClient.app"),
      clientApp
    )
    // Tauri builds all bins; rebuild headless roles last so the desktop feature
    // cannot leak into the Service/CLI packaged below.
    Object.assign(env, buildPolicy())
    const native = spawnSync(
      "cargo",
      [
        "build",
        "--manifest-path",
        path.join(source, "src-tauri/Cargo.toml"),
        "--release",
        "--no-default-features",
        "--features",
        "isolated-release",
        "--bin",
        "oris-service",
        "--bin",
        "oris",
        "-j",
        String(env.CARGO_BUILD_JOBS),
      ],
      {
        cwd: source,
        env,
        stdio: "inherit",
      }
    )
    if (native.status !== 0)
      throw new Error("Independent Service/CLI release build failed.")
    const artifacts = path.join(output, "artifacts")
    buildPolicy()
    fs.mkdirSync(artifacts)
    const assembled = spawnSync(
      "python3",
      [
        path.join(source, "scripts/package-service-mac.py"),
        "--service",
        path.join(cache, "release/oris-service"),
        "--cli",
        path.join(cache, "release/oris"),
        "--client-app",
        clientApp,
        "--resources",
        path.join(source, "src-tauri/resources"),
        "--output",
        path.join(artifacts, "ORIS.app"),
        "--identity",
        identity,
      ],
      {
        cwd: source,
        env,
        stdio: "inherit",
      }
    )
    if (assembled.status !== 0)
      throw new Error("Service package assembly/signature validation failed.")
    fs.writeFileSync(
      path.join(artifacts, "INSTALLATION.txt"),
      "ORIS independent user-session Service\n\n" +
        "This image contains a signed Service app with its CLI and GUI client.\n" +
        "Do not drag it over an existing installation or open it against real data.\n" +
        "Use the reviewed native CLI migration/install procedure in\n" +
        "docs/service-refactor/INSTALLATION.md and MAC_CUTOVER.md.\n" +
        "Package verification does not establish notarization or permission continuity.\n" +
        "This build command does not install, launch, notarize or upload the app.\n",
      { flag: "wx" }
    )
    const dmg = path.join(output, "ORIS.dmg")
    buildPolicy()
    for (const args of [
      [
        "create",
        "-volname",
        "ORIS",
        "-srcfolder",
        artifacts,
        "-format",
        "UDZO",
        "-nospotlight",
        dmg,
      ],
      ["verify", dmg],
    ]) {
      const result = spawnSync("hdiutil", args, {
        cwd: source,
        env,
        stdio: "inherit",
      })
      if (result.status !== 0)
        throw new Error("Service disk image creation/verification failed.")
    }
    const digest = createHash("sha256")
    for await (const chunk of fs.createReadStream(dmg)) digest.update(chunk)
    fs.writeFileSync(
      path.join(output, "release-artifact.json"),
      JSON.stringify(
        {
          schema: 1,
          build_id: env.ORIS_BUILD_ID,
          app: path.join(artifacts, "ORIS.app"),
          dmg,
          dmg_sha256: digest.digest("hex"),
          dmg_verified: true,
          notarization: "not_performed",
          installed: false,
        },
        null,
        2
      ) + "\n",
      { flag: "wx" }
    )
    console.log(`Service app artifact: ${path.join(artifacts, "ORIS.app")}`)
    console.log(`Verified disk image: ${dmg}`)
    console.log(
      "Installation is separate: this command does not replace the installed application."
    )
    console.log(
      `Shared Cargo cache (separate debug/release profiles): ${cache}`
    )
  }
} finally {
  if (
    fs.existsSync(lock) &&
    fs.readFileSync(lock, "utf8") === String(process.pid)
  )
    fs.unlinkSync(lock)
}
