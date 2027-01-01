"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { matrix } = require("./native-contract.cjs");

test("Plasma is a canonical native x64 package on Linux", () => {
  const [entry] = matrix();
  assert.deepEqual(matrix().map(host => host.id), ["linux-x64"]);
  assert.equal(entry.contract, "canonical");
  assert.equal(entry.runner, "ubuntu-24.04");
  assert.equal(entry.target, "linux-x86_64");
  assert.equal(entry.policy, "hosts/linux/targets/x86_64/target.json");
  assert.equal(entry.file, "linux-x64.tar.gz");
  assert.equal(entry.benchmark, false);
  assert.equal(entry.diagnostics, "build/temp/linux-diagnostics");
});

test("a hostless consumer has an empty matrix, and partial contracts fail", t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "desktop-hosts-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  assert.deepEqual(matrix(root), []);
  const directory = path.join(root, "source/hosts/linux-demo");
  fs.mkdirSync(directory, { recursive: true });
  fs.writeFileSync(path.join(directory, "ci.json"), "{}");
  assert.throws(() => matrix(root), /Incomplete host contract/);
});

test("a host can declare its own commands without Rust or ZIP conventions", t => {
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
