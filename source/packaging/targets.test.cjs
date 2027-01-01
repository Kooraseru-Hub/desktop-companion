"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { discover, matrix, runOperation } = require("./targets.cjs");

const REPO_ROOT = path.resolve(__dirname, "../..");

function makeFixture(t, targets, extras = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "dc-targets-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  for (const [rel, content] of Object.entries(extras)) {
    const dest = path.join(root, rel);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.writeFileSync(dest, content);
  }
  for (const [rel, doc] of Object.entries(targets)) {
    const dest = path.join(root, rel);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.writeFileSync(dest, typeof doc === "string" ? doc : JSON.stringify(doc, null, 2));
  }
  return root;
}

function validManifest(overrides = {}) {
  return {
    schemaVersion: 1,
    runtime: { entry: "hosts/linux/runtime/mod.rs" },
    nativeBuild: {
      releaseId: "linux-x64",
      runner: "ubuntu-24.04",
      containerPlatform: "linux/amd64",
      prepare: ["node", "hosts/linux/targets/ci.cjs", "prepare"],
      build: ["node", "hosts/linux/targets/ci.cjs", "build"],
      test: ["node", "hosts/linux/targets/ci.cjs", "test"],
      artifact: "build/artifacts/application/linux-x64.tar.gz",
      benchmark: false,
      diagnostics: "build/temp/linux-diagnostics",
    },
    ...overrides,
  };
}

const baseExtras = {
  "hosts/linux/runtime/mod.rs": "pub struct Native;\n",
  "hosts/linux/targets/ci.cjs": "console.log(JSON.stringify({ CI_BUILD_TARGET: process.env.CI_BUILD_TARGET, CI_HOST_TARGET: process.env.CI_HOST_TARGET, CI_HOST_ARCHITECTURE: process.env.CI_HOST_ARCHITECTURE, CI_HOST_POLICY: process.env.CI_HOST_POLICY, CI_HOST_ARTIFACT: process.env.CI_HOST_ARTIFACT, CI_HOST_FILE: process.env.CI_HOST_FILE, CI_CONTAINER_PLATFORM: process.env.CI_CONTAINER_PLATFORM }));\n",
};

test("repository lists both Linux targets and ships only x86_64", () => {
  const all = discover(REPO_ROOT);
  assert.deepEqual(all.map(r => r.id), ["linux-aarch64", "linux-x86_64"]);
  const ship = matrix(REPO_ROOT);
  assert.deepEqual(ship.map(r => r.id), ["linux-x64"]);
  assert.equal(ship[0].target, "linux-x86_64");
  assert.equal(ship[0].runner, "ubuntu-24.04");
  assert.equal(ship[0].policy, "hosts/linux/targets/x86_64/target.json");
  assert.equal(ship[0].artifact, "build/artifacts/application/linux-x64.tar.gz");
  assert.ok(ship[0].cache_paths.split("\n").includes("build/temp/cargo"));
  assert.match(ship[0].cache_key, /^[a-f0-9]{64}$/);
});

test("hostless checkout yields empty inventory", t => {
  const root = makeFixture(t, {});
  assert.deepEqual(discover(root), []);
  assert.deepEqual(matrix(root), []);
});

test("mixed legacy and canonical layouts are rejected", t => {
  const root = makeFixture(
    t,
    { "hosts/linux/targets/x86_64/target.json": validManifest() },
    { ...baseExtras, "source/hosts/linux-old/host.toml": "" },
  );
  assert.throws(() => discover(root), /Conflicting legacy/);
});

test("invalid schema, duplicate aliases, duplicate artifacts, escaping paths, and bad interpreters are rejected", t => {
  const badSchema = makeFixture(t, { "hosts/linux/targets/x86_64/target.json": { schemaVersion: 2, runtime: { entry: "hosts/linux/runtime/mod.rs" }, nativeBuild: null } }, baseExtras);
  assert.throws(() => discover(badSchema), /Invalid target manifest/);

  const badArch = makeFixture(t, { "hosts/linux/targets/mips64/target.json": { schemaVersion: 1, runtime: { entry: "hosts/linux/runtime/mod.rs" }, nativeBuild: null } }, baseExtras);
  assert.throws(() => discover(badArch), /Unsupported target architecture/);

  const dupAlias = makeFixture(t, {
    "hosts/linux/targets/x86_64/target.json": validManifest({ aliases: ["shared-alias"] }),
    "hosts/linux/targets/aarch64/target.json": { schemaVersion: 1, aliases: ["shared-alias"], runtime: { entry: "hosts/linux/runtime/mod.rs" }, nativeBuild: null },
  }, baseExtras);
  assert.throws(() => discover(dupAlias), /Duplicate target identity or alias/);

  const dupArtifact = makeFixture(t, {
    "hosts/linux/targets/x86_64/target.json": validManifest(),
    "hosts/linux/targets/aarch64/target.json": validManifest({ nativeBuild: { ...validManifest().nativeBuild, releaseId: "linux-arm64" } }),
  }, baseExtras);
  assert.throws(() => discover(dupArtifact), /Duplicate artifact path/);

  const escapingRuntime = makeFixture(t, {
    "hosts/linux/targets/x86_64/target.json": validManifest({ runtime: { entry: "hosts/windows/runtime/mod.rs" } }),
  }, { ...baseExtras, "hosts/windows/runtime/mod.rs": "pub struct Native;\n" });
  assert.throws(() => discover(escapingRuntime), /escapes host owner/);

  const outsideArtifact = makeFixture(t, {
    "hosts/linux/targets/x86_64/target.json": validManifest({ nativeBuild: { ...validManifest().nativeBuild, artifact: "dist/app.tar.gz" } }),
  }, baseExtras);
  assert.throws(() => discover(outsideArtifact), /Invalid target manifest/);

  const badInterpreter = makeFixture(t, {
    "hosts/linux/targets/x86_64/target.json": validManifest({ nativeBuild: { ...validManifest().nativeBuild, build: ["sh", "-c", "echo hi"] } }),
  }, baseExtras);
  assert.throws(() => discover(badInterpreter), /Unsupported interpreter/);

  const symlinkRoot = makeFixture(t, { "hosts/linux/targets/x86_64/target.json": validManifest() }, { "hosts/linux/targets/ci.cjs": "" });
  fs.mkdirSync(path.join(symlinkRoot, "hosts/linux/runtime"), { recursive: true });
  fs.writeFileSync(path.join(symlinkRoot, "real.rs"), "");
  fs.symlinkSync(path.join(symlinkRoot, "real.rs"), path.join(symlinkRoot, "hosts/linux/runtime/mod.rs"));
  assert.throws(() => discover(symlinkRoot), /Symlink rejected/);
});

test("runOperation normalizes target environment without .github", t => {
  const root = makeFixture(t, { "hosts/linux/targets/x86_64/target.json": validManifest() }, baseExtras);
  const { execFileSync } = require("node:child_process");
  const out = execFileSync(process.execPath, [path.join(__dirname, "targets.cjs"), "run", "--target", "linux-x64", "build"], {
    cwd: root,
    encoding: "utf8",
  });
  const env = JSON.parse(out.trim());
  assert.equal(env.CI_BUILD_TARGET, "linux-x86_64");
  assert.equal(env.CI_HOST_TARGET, "linux-x64");
  assert.equal(env.CI_HOST_ARCHITECTURE, "x86_64");
  assert.equal(env.CI_HOST_POLICY, "hosts/linux/targets/x86_64/target.json");
  assert.equal(env.CI_HOST_ARTIFACT, "build/artifacts/application/linux-x64.tar.gz");
  assert.equal(env.CI_HOST_FILE, "linux-x64.tar.gz");
  assert.equal(env.CI_CONTAINER_PLATFORM, "linux/amd64");
  assert.equal(typeof runOperation, "function");
});
