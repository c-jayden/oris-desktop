// Cargo calls this after compilation. No password, trust rule, or Keychain ACL is changed.
import { signingIdentity } from "./signing.mjs"
import { spawn, spawnSync } from "node:child_process"
import path from "node:path"
import { fileURLToPath } from "node:url"
const [binary, ...args] = process.argv.slice(2)
if (!binary) throw new Error("Cargo did not provide an executable.")
const identity = signingIdentity()
const root = fileURLToPath(new URL("../", import.meta.url))
const signed = spawnSync(
  "codesign",
  [
    "--force",
    "--sign",
    identity,
    "--identifier",
    "com.jaydenh.oris",
    "--entitlements",
    path.join(root, "src-tauri/native/Entitlements.plist"),
    "--timestamp=none",
    binary,
  ],
  { stdio: "inherit" }
)
if (signed.status !== 0) process.exit(signed.status ?? 1)
const child = spawn(binary, args, { stdio: "inherit" })
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"])
  process.on(signal, () => child.kill(signal))
child.on("error", (error) => {
  console.error(error.message)
  process.exit(1)
})
child.on("exit", (code) => process.exit(code ?? 1))
