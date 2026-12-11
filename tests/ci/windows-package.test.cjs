"use strict";

const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { verifyMachine, verifyResources } = require("../../source/packaging/test-windows.cjs");

function temporary(t) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "desktop-package-test-"));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  return directory;
}

test("package executable must have the declared Windows machine type", t => {
  const file = path.join(temporary(t), "companion.exe");
  const binary = Buffer.alloc(70);
  binary.write("MZ");
  binary.writeUInt32LE(64, 60);
  binary.write("PE\0\0", 64);
  binary.writeUInt16LE(0x8664, 68);
  fs.writeFileSync(file, binary);
  verifyMachine(file, "x86_64");
  assert.throws(() => verifyMachine(file, "aarch64"), /Incorrect executable architecture/);
});

test("package resource validation catches a corrupt factory payload", t => {
  const directory = temporary(t);
  const resources = path.join(directory, "share/desktop-companion/resources");
  fs.mkdirSync(resources, { recursive: true });
  const payload = path.join(resources, "asset");
  fs.writeFileSync(payload, "factory");
  fs.writeFileSync(path.join(resources, "manifest.json"), JSON.stringify({
    defaults: { model: "asset", idle: "asset", walk: "asset" },
    files: { asset: { sha256: createHash("sha256").update("factory").digest("hex") } },
  }));
  verifyResources(directory);
  fs.writeFileSync(payload, "changed");
  assert.throws(() => verifyResources(directory), /asset/);
});
