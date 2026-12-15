"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { matrix } = require("./hosts.cjs");

test("Windows package contracts select the matching native runner and toolchain", () => {
  const entries = matrix().filter(entry => entry.id.startsWith("windows-"));
  assert.deepEqual(entries.map(entry => [entry.id, entry.runner, entry.target, entry.file]), [
    ["windows-arm64", "windows-11-arm", "windows-aarch64", "windows-arm64.zip"],
    ["windows-x64", "windows-2025", "windows-x86_64", "windows-x64.zip"],
  ]);
  for (const entry of entries) {
    assert.match(entry.cache_key, /^[a-f0-9]{64}$/);
    assert.ok(entry.cache_paths.includes("build/temp/cargo"));
    assert.deepEqual(entry.build, ["lune", "run", "source/packaging/windows-ci"]);
  }
  assert.notEqual(entries[0].cache_key, entries[1].cache_key);
});

test("Plasma is a native x64 package on Linux", () => {
  const entry = matrix().find(host => host.id === "linux-x64");
  assert.equal(entry.runner, "ubuntu-24.04");
  assert.equal(entry.target, "linux-x86_64");
  assert.equal(entry.file, "linux-x64.tar.gz");
  assert.equal(entry.benchmark, false);
  assert.deepEqual(entry.build, ["bash", "source/packaging/linux-ci.sh", "build"]);
});

test("a hostless consumer needs no Windows runner, and partial contracts fail", t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "desktop-hosts-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  assert.deepEqual(matrix(root), []);
  const directory = path.join(root, "source/hosts/windows-arm64");
  fs.mkdirSync(directory, { recursive: true });
  assert.throws(() => matrix(root), /Incomplete host contract/);
});

test("a non-Windows host can declare its own commands without Rust or ZIP conventions", t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "native-hosts-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const directory = path.join(root, "source/hosts/linux-demo");
  fs.mkdirSync(directory, { recursive: true });
  fs.writeFileSync(path.join(directory, "host.toml"), 'architecture = "x86_64"\nartifacts = ["build/artifacts/application/demo.tar"]\n');
  fs.writeFileSync(path.join(directory, "init.luau"), "return {}\n");
  fs.writeFileSync(path.join(directory, "policy.toml"), 'runner = "ubuntu-latest"\n');
  const contract = {
    version: 1, policy: "source/hosts/linux-demo/policy.toml", target: "linux-x86_64",
    requiresLune: false, benchmark: false, prepare: ["node", "-v"], build: ["node", "-v"], test: ["node", "-v"],
  };
  const declaration = path.join(directory, "ci.json");
  fs.writeFileSync(declaration, JSON.stringify(contract));
  const [host] = matrix(root);
  assert.equal(host.runner, "ubuntu-latest");
  assert.equal(host.file, "demo.tar");
  assert.equal(host.cache_paths, "");
  assert.equal(host.benchmark, false);
  fs.writeFileSync(declaration, JSON.stringify({ ...contract, policy: "../outside.toml" }));
  assert.throws(() => matrix(root), /Unsafe native input/);
});
