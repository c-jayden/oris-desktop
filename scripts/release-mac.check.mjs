// Exercise release orchestration with disposable tool stubs; no signing or build.
import test from "node:test"
import assert from "node:assert/strict"
import fs from "node:fs"
import os from "node:os"
import path from "node:path"
import { spawnSync } from "node:child_process"
import { createHash } from "node:crypto"
import { fileURLToPath } from "node:url"

function fixture(t, failure = "") {
  const root = fs.realpathSync(
    fs.mkdtempSync(path.join(os.tmpdir(), "oris-release-test-"))
  )
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const scripts = path.join(root, "scripts")
  const bin = path.join(root, "tools")
  fs.mkdirSync(scripts)
  fs.mkdirSync(bin)
  fs.mkdirSync(path.join(root, "node_modules"))
  fs.copyFileSync(
    fileURLToPath(new URL("./release-mac.mjs", import.meta.url)),
    path.join(scripts, "release-mac.mjs")
  )
  fs.writeFileSync(
    path.join(scripts, "signing.mjs"),
    'export function signingIdentity() { return "fixture-signing-identity" }\n'
  )
  const record = `const fs=require('node:fs'), path=require('node:path');
const log=(step)=>fs.appendFileSync(process.env.TEST_RELEASE_LOG,JSON.stringify({step,jobs:process.env.CARGO_BUILD_JOBS,incremental:process.env.CARGO_INCREMENTAL,codegenUnits:process.env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS,target:process.env.CARGO_TARGET_DIR,unapprovedAppleOptions:Object.keys(process.env).some(name=>name.startsWith('APPLE_')&&name!=='APPLE_SIGNING_IDENTITY')})+'\\n');`
  fs.writeFileSync(
    path.join(scripts, "tauri.mjs"),
    `import { createRequire } from 'node:module'; const require=createRequire(import.meta.url); ${record}
log('tauri');fs.mkdirSync(path.join(process.env.CARGO_TARGET_DIR,'release/bundle/macos/ORISClient.app'),{recursive:true});`
  )
  for (const name of ["build_policy.py", "package-service-mac.py"])
    fs.writeFileSync(path.join(scripts, name), "# fixture\n")
  const write = (name, body) =>
    fs.writeFileSync(
      path.join(bin, name),
      `#!${process.execPath}\n${record}\n${body}`,
      { mode: 0o700 }
    )
  write(
    "git",
    `process.stdout.write(${JSON.stringify(["scripts/tauri.mjs", "scripts/signing.mjs", "scripts/build_policy.py", "scripts/package-service-mac.py"].join("\0") + "\0")});`
  )
  write(
    "python3",
    `const args=process.argv.slice(2);
if(args[0].endsWith('build_policy.py')){
 log('policy');if(process.env.TEST_RELEASE_FAILURE==='disk'){console.error('Build refused: fixture low disk');process.exit(1)}
 console.log(JSON.stringify({CARGO_BUILD_JOBS:'4',CARGO_INCREMENTAL:'1',CARGO_PROFILE_DEV_DEBUG:'line-tables-only',CARGO_PROFILE_TEST_DEBUG:'line-tables-only',RUST_TEST_THREADS:'4',CARGO_TARGET_DIR:path.join(process.env.TEST_RELEASE_ROOT,'src-tauri/target')}));
}else{
 log('assemble');const value=flag=>args[args.indexOf(flag)+1];
 for(const flag of ['--service','--cli','--client-app'])if(!fs.existsSync(value(flag)))throw Error('Missing built role');
 fs.mkdirSync(value('--output'),{recursive:true});
}`
  )
  write(
    "cargo",
    `log('cargo');for(const name of ['oris-service','oris'])fs.writeFileSync(path.join(process.env.CARGO_TARGET_DIR,'release',name),'fixture');`
  )
  write(
    "hdiutil",
    `const args=process.argv.slice(2);log('hdiutil:'+args[0]);
if(args[0]==='create')fs.writeFileSync(args.at(-1),'fixture disk image');
else if(process.env.TEST_RELEASE_FAILURE==='verify')process.exit(1);`
  )
  const log = path.join(root, "calls.jsonl")
  const result = spawnSync(
    process.execPath,
    [path.join(scripts, "release-mac.mjs")],
    {
      env: {
        ...process.env,
        PATH: `${bin}:${process.env.PATH}`,
        TEST_RELEASE_LOG: log,
        TEST_RELEASE_ROOT: root,
        TEST_RELEASE_FAILURE: failure,
        APPLE_CERTIFICATE: "fixture-must-not-import",
        APPLE_API_KEY_PATH: "fixture-must-not-upload",
        CARGO_BUILD_JOBS: "99",
        CARGO_INCREMENTAL: "1",
        CARGO_TARGET_DIR: path.join(root, "unwanted-cache"),
      },
      encoding: "utf8",
      timeout: 30_000,
    }
  )
  return {
    root,
    result,
    calls: fs.existsSync(log)
      ? fs.readFileSync(log, "utf8").trim().split("\n").map(JSON.parse)
      : [],
  }
}

test(
  "release roles share bounded cache and verified DMG has a digest",
  { skip: process.platform !== "darwin" },
  (t) => {
    const f = fixture(t)
    assert.equal(f.result.status, 0, f.result.stderr)
    assert.deepEqual(
      f.calls.map((call) => call.step),
      [
        "policy",
        "tauri",
        "policy",
        "cargo",
        "policy",
        "assemble",
        "policy",
        "hdiutil:create",
        "hdiutil:verify",
      ]
    )
    for (const call of f.calls.filter((call) => call.step !== "policy")) {
      assert.equal(call.jobs, "4")
      assert.equal(call.incremental, "0")
      assert.equal(call.codegenUnits, "16")
      assert.equal(call.target, path.join(f.root, "src-tauri/target"))
      assert.equal(call.unapprovedAppleOptions, false)
    }
    const parent = path.join(f.root, ".release-builds")
    const output = path.join(
      parent,
      fs.readdirSync(parent).find((name) => name.startsWith("mac-"))
    )
    const report = JSON.parse(
      fs.readFileSync(path.join(output, "release-artifact.json"))
    )
    assert.equal(report.dmg_verified, true)
    assert.equal(
      report.dmg_sha256,
      createHash("sha256").update(fs.readFileSync(report.dmg)).digest("hex")
    )
    assert.equal(report.installed, false)
    assert.equal(report.notarization, "not_performed")
    assert.equal(
      fs.existsSync(path.join(output, "client.noindex/ORISClient.app")),
      true
    )
    assert.equal(
      fs.existsSync(
        path.join(
          f.root,
          "src-tauri/target/release/bundle/macos/ORISClient.app"
        )
      ),
      false
    )
    assert.equal(fs.existsSync(path.join(parent, "release-target")), false)
    assert.equal(fs.existsSync(path.join(parent, ".release-build.lock")), false)
  }
)

test(
  "low disk refuses before snapshot, cache or build mutation",
  { skip: process.platform !== "darwin" },
  (t) => {
    const f = fixture(t, "disk")
    assert.notEqual(f.result.status, 0)
    assert.match(f.result.stderr, /Build refused/)
    assert.deepEqual(
      f.calls.map((call) => call.step),
      ["policy"]
    )
    assert.equal(fs.existsSync(path.join(f.root, ".release-builds")), false)
    assert.equal(fs.existsSync(path.join(f.root, "src-tauri")), false)
  }
)

test(
  "failed disk image verification retains artifacts without success record",
  { skip: process.platform !== "darwin" },
  (t) => {
    const f = fixture(t, "verify")
    assert.notEqual(f.result.status, 0)
    const parent = path.join(f.root, ".release-builds")
    const output = path.join(
      parent,
      fs.readdirSync(parent).find((name) => name.startsWith("mac-"))
    )
    assert.equal(fs.existsSync(path.join(output, "artifacts/ORIS.app")), true)
    assert.equal(
      fs.existsSync(path.join(output, "release-artifact.json")),
      false
    )
    assert.equal(fs.existsSync(path.join(parent, ".release-build.lock")), false)
  }
)
