// Keep the normal Tauri CLI, but sign rebuilt macOS dev executables before launch.
import { signingIdentity } from "./signing.mjs"
import { spawn } from "node:child_process"
import { fileURLToPath } from "node:url"
import path from "node:path"
const root = fileURLToPath(new URL("../", import.meta.url))
const args = process.argv.slice(2)
const env = { ...process.env }
if (process.platform === "darwin" && args[0] === "dev") {
  const runner = path.join(root, "scripts/run-signed.mjs")
  if (/\s/.test(runner))
    throw new Error("Signed dev runner needs a project path without spaces.")
  const target = process.arch === "arm64" ? "AARCH64" : "X86_64"
  env[`CARGO_TARGET_${target}_APPLE_DARWIN_RUNNER`] = `node ${runner}`
}
if (process.platform === "darwin" && args[0] === "build") {
  env.APPLE_SIGNING_IDENTITY = signingIdentity()
}
const child = spawn(path.join(root, "node_modules/.bin/tauri"), args, {
  cwd: root,
  env,
  stdio: "inherit",
})
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"])
  process.on(signal, () => child.kill(signal))
child.on("error", (error) => {
  console.error(error.message)
  process.exit(1)
})
child.on("exit", (code) => process.exit(code ?? 1))
