// Test the signing workflow with stub executables, never the user's private key.
import test from "node:test"
import assert from "node:assert/strict"
import fs from "node:fs"
import os from "node:os"
import path from "node:path"
import { spawnSync } from "node:child_process"
import { fileURLToPath } from "node:url"
const runner = fileURLToPath(new URL("./run-signed.mjs", import.meta.url))
function fixture(t, duplicate = false, fail = false) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "oris-sign-test-"))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const write = (name, code) =>
    fs.writeFileSync(path.join(dir, name), `#!${process.execPath}\n${code}`, {
      mode: 0o700,
    })
  write(
    "security",
    `console.log('  1) ${"A".repeat(40)} "Apple Development: Test"');${duplicate ? `console.log('  2) ${"B".repeat(40)} "Apple Development: Second"')` : ""}`
  )
  write(
    "codesign",
    `require('fs').writeFileSync(process.env.TEST_SIGN_LOG, JSON.stringify(process.argv.slice(2)));process.exit(${fail ? 1 : 0})`
  )
  write(
    "app",
    `require('fs').writeFileSync(process.env.TEST_RUN_LOG, 'launched')`
  )
  const env = {
    ...process.env,
    PATH: `${dir}:${process.env.PATH}`,
    TEST_SIGN_LOG: path.join(dir, "sign.json"),
    TEST_RUN_LOG: path.join(dir, "run.txt"),
  }
  delete env.APPLE_SIGNING_IDENTITY
  delete env.ORIS_DEV_SIGNING_IDENTITY
  return {
    dir,
    env,
    run: () =>
      spawnSync(process.execPath, [runner, path.join(dir, "app")], {
        env,
        encoding: "utf8",
      }),
  }
}
test("signs with a stable identifier before launch", (t) => {
  const f = fixture(t)
  const result = f.run()
  assert.equal(result.status, 0, result.stderr)
  const args = JSON.parse(fs.readFileSync(f.env.TEST_SIGN_LOG))
  assert.equal(args[args.indexOf("--identifier") + 1], "com.jaydenh.oris")
  assert.equal(args[args.indexOf("--sign") + 1], "A".repeat(40))
  assert.ok(fs.existsSync(f.env.TEST_RUN_LOG))
})
test("does not guess between multiple certificates", (t) => {
  const f = fixture(t, true)
  assert.notEqual(f.run().status, 0)
  assert.equal(fs.existsSync(f.env.TEST_RUN_LOG), false)
})
test("does not launch after signing fails", (t) => {
  const f = fixture(t, false, true)
  assert.notEqual(f.run().status, 0)
  assert.equal(fs.existsSync(f.env.TEST_RUN_LOG), false)
})
