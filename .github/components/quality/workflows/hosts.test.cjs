"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { matrix } = require("./hosts.cjs");

test("Windows package contracts select the matching native runner and toolchain", () => {
  const entries = matrix();
  assert.deepEqual(entries.map(entry => [entry.id, entry.runner, entry.target, entry.file]), [
    ["windows-arm64", "windows-11-arm", "windows-aarch64", "windows-arm64.zip"],
    ["windows-x64", "windows-2025", "windows-x86_64", "windows-x64.zip"],
  ]);
  for (const entry of entries)
    assert.equal(entry.toolchain, entry.rust + "-" + entry.architecture + "-pc-windows-msvc");
});

test("a hostless consumer needs no Windows runner, and partial contracts fail", t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "desktop-hosts-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  assert.deepEqual(matrix(root), []);
  const directory = path.join(root, "source/hosts/windows-arm64");
  fs.mkdirSync(directory, { recursive: true });
  assert.throws(() => matrix(root), /Incomplete host contract/);
});
