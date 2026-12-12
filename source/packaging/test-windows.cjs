"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { performance } = require("node:perf_hooks");

const MACHINE = { aarch64: 0xaa64, x86_64: 0x8664 };

function verifyMachine(executable, architecture) {
  const descriptor = fs.openSync(executable, "r");
  try {
    const dos = Buffer.alloc(64);
    assert.equal(fs.readSync(descriptor, dos, 0, dos.length, 0), dos.length);
    assert.equal(dos.subarray(0, 2).toString(), "MZ");
    const pe = Buffer.alloc(6);
    assert.equal(fs.readSync(descriptor, pe, 0, pe.length, dos.readUInt32LE(60)), pe.length);
    assert.equal(pe.subarray(0, 4).toString(), "PE\0\0");
    assert.equal(pe.readUInt16LE(4), MACHINE[architecture], "Incorrect executable architecture");
  } finally {
    fs.closeSync(descriptor);
  }
}

function verifyResources(packageRoot) {
  const resources = path.join(packageRoot, "share/desktop-companion/resources");
  const manifest = JSON.parse(fs.readFileSync(path.join(resources, "manifest.json"), "utf8"));
  for (const category of ["model", "idle", "walk"])
    assert.ok(Object.hasOwn(manifest.files, manifest.defaults[category]), "Missing factory default " + category);
  const expectedFiles = ["manifest.json", ...Object.keys(manifest.files)].sort();
  const actualFiles = fs.readdirSync(resources, { recursive: true, withFileTypes: true })
    .filter(entry => !entry.isDirectory())
    .map(entry => path.relative(resources, path.join(entry.parentPath, entry.name)).split(path.sep).join("/"))
    .sort();
  assert.deepEqual(actualFiles, expectedFiles, "Unexpected packaged resource inventory");
  for (const [relative, entry] of Object.entries(manifest.files)) {
    assert.ok(relative.split("/").every(part => /^[\w.-]+$/.test(part) && part !== "." && part !== ".."));
    const file = fs.realpathSync(path.join(resources, relative));
    assert.ok(file.startsWith(fs.realpathSync(resources) + path.sep), "Factory payload escapes the package");
    assert.equal(createHash("sha256").update(fs.readFileSync(file)).digest("hex"), entry.sha256, relative);
  }
}

function probe(executable, cwd, env) {
  const start = performance.now();
  const result = spawnSync(executable, ["--windows-host-check"], { cwd, env, windowsHide: true, timeout: 30000 });
  const elapsed = performance.now() - start;
  if (result.error) throw result.error;
  assert.equal(result.status, 0, String(result.stderr || result.stdout || result.signal));
  return elapsed;
}

function execute(executable, args, cwd, env) {
  const start = performance.now();
  const result = spawnSync(executable, args, { cwd, env, windowsHide: true, encoding: "utf8", timeout: 90000 });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, String(result.stderr || result.stdout || result.signal));
  return { elapsed: performance.now() - start, stdout: result.stdout };
}

function verifyState(executable, packageRoot, cwd, env) {
  const model = fs.realpathSync(path.join(packageRoot, "share/desktop-companion/resources"));
  const result = execute(executable, ["--library-state"], cwd, env);
  const { selection } = JSON.parse(result.stdout);
  assert.equal(selection.failure, null, "packaged factory model is not loadable");
  assert.ok(selection.factory_default?.path && selection.desired?.path, "factory model was not discovered from the executable");
  const expected = fs.realpathSync(selection.factory_default.path);
  assert.ok(expected.startsWith(model + path.sep), "factory model resolved outside the package");
  assert.equal(fs.realpathSync(selection.desired.path), expected);
  return result.elapsed;
}

function verifyProvenance(packageRoot, architecture, revision, expectedToolchain) {
  const metadata = JSON.parse(fs.readFileSync(path.join(packageRoot, "share/desktop-companion/build.json"), "utf8"));
  assert.equal(metadata.version, 1);
  assert.match(metadata.revision, /^[a-f0-9]{40}$/);
  assert.equal(metadata.revision, revision, "package revision does not match the measured checkout");
  assert.equal(metadata.host, "windows-" + (architecture === "aarch64" ? "arm64" : "x64"));
  assert.equal(metadata.target, "windows-" + architecture);
  assert.equal(metadata.profile, "release", "benchmark must use a release package");
  assert.match(metadata.toolchain, new RegExp("^\\d+\\.\\d+\\.\\d+-" + architecture + "-pc-windows-msvc$"));
  if (expectedToolchain) assert.equal(metadata.toolchain, expectedToolchain, "package toolchain does not match host policy");
  return metadata;
}

function packageBytes(directory) {
  let bytes = 0;
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const file = path.join(directory, entry.name);
    assert.ok(!entry.isSymbolicLink(), "unexpected package symlink");
    if (entry.isDirectory()) bytes += packageBytes(file);
    else {
      assert.ok(entry.isFile(), "unexpected package entry");
      bytes += fs.statSync(file).size;
    }
  }
  return bytes;
}

function run(packageRoot, architecture, output, archive) {
  assert.equal(process.platform, "win32");
  assert.ok(Object.hasOwn(MACHINE, architecture));
  assert.equal(process.arch, architecture === "aarch64" ? "arm64" : "x64");
  const executable = path.resolve(packageRoot, "bin/desktop-companion.exe");
  assert.deepEqual(fs.readdirSync(packageRoot).sort(), ["bin", "share"]);
  assert.deepEqual(fs.readdirSync(path.join(packageRoot, "bin")), ["desktop-companion.exe"]);
  assert.deepEqual(fs.readdirSync(path.join(packageRoot, "share")), ["desktop-companion"]);
  assert.deepEqual(fs.readdirSync(path.join(packageRoot, "share/desktop-companion")).sort(), ["build.json", "resources"]);
  verifyMachine(executable, architecture);
  verifyResources(packageRoot);
  verifyProvenance(packageRoot, architecture, process.env.MEASURED_SHA || process.env.GITHUB_SHA, process.env.CI_EXPECTED_RUST_TOOLCHAIN);
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), "companion-package-"));
  const env = { ...process.env, DESKTOP_COMPANION_DATA: path.join(cwd, "data"), XDG_RUNTIME_DIR: path.join(cwd, "runtime") };
  delete env.DESKTOP_COMPANION_RESOURCES;
  delete env.DESKTOP_COMPANION_PROFILE;
  try {
    probe(executable, cwd, env);
    verifyState(executable, packageRoot, cwd, env);
    execute(executable, ["--preference-set", "mouse_tracking", "false"], cwd, env);
    const persisted = execute(executable, ["--preference-get", "mouse_tracking"], cwd, env);
    assert.deepEqual(JSON.parse(persisted.stdout), { value: false }, "preference did not survive process restart");
    const sizes = {
      "windows.executable.bytes": fs.statSync(executable).size,
      "windows.package.extracted.bytes": packageBytes(packageRoot),
      ...(archive ? { "windows.package.archive.bytes": fs.statSync(archive).size } : {}),
    };
    const trials = Array.from({ length: 5 }, (_, index) => ({
      trial: index + 1,
      samples: [{ side: "head", metrics: {
        "windows.host-probe.ms": probe(executable, cwd, env),
        "windows.factory-model-check.ms": verifyState(executable, packageRoot, cwd, env),
        ...sizes,
      } }],
    }));
    fs.mkdirSync(output, { recursive: true });
    fs.writeFileSync(path.join(output, "result.json"), JSON.stringify({
      version: 1,
      scope: "source",
      repository: env.GITHUB_REPOSITORY || "Kooraseru-Hub/desktop-companion",
      head: env.MEASURED_SHA || env.GITHUB_SHA,
      run: env.GITHUB_RUN_ID || String(Date.now()),
      attempt: env.GITHUB_RUN_ATTEMPT || "1",
      engine: (env.GITHUB_ACTIONS === "true" ? "Windows hosted CI " : "Windows local package ") + architecture + " " + os.release(),
      started: new Date(performance.timeOrigin).toISOString(),
      trials,
    }, null, 2) + "\n");
  } finally {
    fs.rmSync(cwd, { recursive: true, force: true });
  }
}

if (require.main === module) run(...process.argv.slice(2));
module.exports = { verifyMachine, verifyResources, verifyProvenance, packageBytes };
