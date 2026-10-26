// Exercise the copy audit with temporary source fixtures rather than the running application.
import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import fs from "node:fs"
import os from "node:os"
import path from "node:path"
import { fileURLToPath } from "node:url"
import test from "node:test"

const auditor = fileURLToPath(new URL("./audit-i18n.mjs", import.meta.url))

function audit(files, catalog) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "oris-i18n-audit-"))
  try {
    const inputs = {
      "src/locales/en.json": JSON.stringify(catalog),
      ...files,
    }
    for (const [name, text] of Object.entries(inputs)) {
      const target = path.join(directory, name)
      fs.mkdirSync(path.dirname(target), { recursive: true })
      fs.writeFileSync(target, text)
    }
    return spawnSync(process.execPath, [auditor], {
      cwd: directory,
      encoding: "utf8",
      timeout: 15000,
    })
  } finally {
    fs.rmSync(directory, { recursive: true, force: true })
  }
}

test("conditional translation branches are checked against the catalog", () => {
  const source = 'const value = t(flag ? "完成" : ("等待"))'
  const accepted = audit(
    { "src/view.tsx": source },
    { 完成: "Done", 等待: "Waiting" }
  )
  assert.equal(accepted.status, 0, accepted.stderr)
  const missing = audit({ "src/view.tsx": source }, { 完成: "Done" })
  assert.equal(missing.status, 1)
  assert.match(missing.stderr, /missing catalog entry 等待/)
})

test("translated branches do not hide raw copy or condition literals", () => {
  const result = audit(
    {
      "src/view.tsx":
        'const value = t(input === "条件" ? "完成" : "等待"); const title = "未翻译"',
    },
    { 完成: "Done", 等待: "Waiting" }
  )
  assert.equal(result.status, 1)
  assert.match(result.stderr, /untranslated literal 条件/)
  assert.match(result.stderr, /untranslated literal 未翻译/)
})

test("reviewed deferred keys still require matching catalog entries", () => {
  const files = {
    "src/lib/automation-runs.ts": 'export const status = { label: "完成" }',
    "src/lib/presentation.ts":
      'const known = { failed: "失败" }; t(known.failed)',
  }
  const accepted = audit(files, { 完成: "Done", 失败: "Failed" })
  assert.equal(accepted.status, 0, accepted.stderr)
  const missing = audit(files, { 完成: "Done" })
  assert.equal(missing.status, 1)
  assert.match(missing.stderr, /missing catalog entry 失败/)
})
