// Read-only copy inventory. Run with a bounded Node heap; does not load the app or providers.
import fs from "node:fs"
import path from "node:path"
import ts from "typescript"
const catalog = JSON.parse(fs.readFileSync("src/locales/en.json", "utf8"))
const han = (value) => /[\p{Script=Han}]/u.test(value)
const failures = []
const reviewedDataFiles = new Set([
  "src/lib/api.ts",
  "src/lib/api-preview.ts",
  "src/lib/api-types.ts",
  "src/lib/i18n.ts",
])
let files = 0,
  calls = 0
const indexes = (value) =>
  [
    ...new Set(
      [...value.matchAll(/\{(\d+)(?:\}|\|)/g)].map((match) => match[1])
    ),
  ]
    .sort()
    .join(",")
for (const [key, value] of Object.entries(catalog)) {
  if (!value.trim() || indexes(key) !== indexes(value))
    failures.push(`Catalog placeholder mismatch: ${key}`)
}
// Conditional branches can each be a translation key; the condition is not a key.
function translationCall(node, source) {
  let value = node
  while (value.parent) {
    const parent = value.parent
    if (
      ts.isParenthesizedExpression(parent) ||
      (ts.isConditionalExpression(parent) &&
        (parent.whenTrue === value || parent.whenFalse === value))
    ) {
      value = parent
      continue
    }
    return ts.isCallExpression(parent) &&
      ["t", "systemText"].includes(parent.expression.getText(source)) &&
      parent.arguments[0] === value
      ? parent
      : null
  }
  return null
}

// These existing producers return keys that their callers pass to t().
function deferredKey(node, file, source) {
  const parent = node.parent
  if (file === "src/lib/automation-runs.ts" && ts.isPropertyAssignment(parent))
    return ["label", "description"].includes(parent.name.getText(source))
  if (file === "src/lib/presentation.ts") {
    for (let owner = parent; owner; owner = owner.parent)
      if (ts.isVariableDeclaration(owner))
        return owner.name.getText(source) === "known"
  }
  return false
}

function walk(directory) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const file = path.join(directory, entry.name)
    if (entry.isDirectory()) {
      if (entry.name !== "locales") walk(file)
      continue
    }
    if (!/\.(ts|tsx)$/.test(file) || /\.test\./.test(file)) continue
    files++
    const text = fs.readFileSync(file, "utf8")
    const source = ts.createSourceFile(
      file,
      text,
      ts.ScriptTarget.Latest,
      true,
      file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS
    )
    function visit(node) {
      if (
        ts.isCallExpression(node) &&
        node.expression.getText(source) === "t" &&
        ts.isStringLiteral(node.arguments[0])
      ) {
        calls++
        if (!(node.arguments[0].text in catalog))
          failures.push(
            `${file}: missing catalog entry ${node.arguments[0].text}`
          )
      }
      if (
        (ts.isStringLiteral(node) ||
          ts.isNoSubstitutionTemplateLiteral(node) ||
          ts.isJsxText(node)) &&
        han(node.text)
      ) {
        const parent = node.parent
        const translated = translationCall(node, source)
        const deferred = deferredKey(node, file, source)
        const catalogKey = Boolean(translated) || deferred
        if (
          (deferred || (translated && translated !== parent)) &&
          !(node.text in catalog)
        )
          failures.push(`${file}: missing catalog entry ${node.text}`)
        const explicitData = reviewedDataFiles.has(file) || node.text === "先生"
        const languageSelfName =
          file === "src/components/oris/app-language-settings.tsx" &&
          node.text === "中文"
        const replayProtocol =
          file === "src/lib/presentation.ts" && node.text === "重播 · "
        if (
          !catalogKey &&
          !explicitData &&
          !languageSelfName &&
          !replayProtocol
        ) {
          const line =
            source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1
          failures.push(
            `${file}:${line}: review untranslated literal ${node.text.trim().slice(0, 100)}`
          )
        }
      }
      if (ts.isTemplateExpression(node)) {
        const copy =
          node.head.text +
          node.templateSpans.map((span) => span.literal.text).join("")
        const example =
          file === "src/pages/connections.tsx" && /^(curl |POST )/.test(copy)
        if (han(copy) && !example)
          failures.push(
            `${file}: review untranslated template ${copy.slice(0, 100)}`
          )
      }
      ts.forEachChild(node, visit)
    }
    visit(source)
  }
}
walk("src")
console.log(
  JSON.stringify(
    {
      files,
      localizedCalls: calls,
      catalogEntries: Object.keys(catalog).length,
      failures: failures.length,
    },
    null,
    2
  )
)
for (const failure of failures.slice(0, 30)) console.error(failure)
process.exitCode = failures.length ? 1 : 0
