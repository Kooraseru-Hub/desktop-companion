"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");

const MACHINE = { aarch64: 0xaa64, x86_64: 0x8664 };
const CRT = /^(?:vcruntime140(?:_1)?|msvcp140(?:_[12]|_atomic_wait|_codecvt_ids)?|concrt140)\.dll$/;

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

function imports(executable) {
  const file = fs.readFileSync(executable);
  assert.equal(file.toString("ascii", 0, 2), "MZ");
  const header = file.readUInt32LE(60);
  assert.equal(file.toString("ascii", header, header + 4), "PE\0\0");
  const count = file.readUInt16LE(header + 6);
  const optional = header + 24;
  const size = file.readUInt16LE(header + 20);
  assert.equal(file.readUInt16LE(optional), 0x20b, "expected a 64-bit Windows executable");
  assert.ok(size >= 128, "missing PE import table");
  const offset = address => {
    for (let i = 0; i < count; i++) {
      const section = optional + size + i * 40;
      const start = file.readUInt32LE(section + 12);
      const length = file.readUInt32LE(section + 16);
      if (address >= start && address < start + length)
        return file.readUInt32LE(section + 20) + address - start;
    }
    throw Error("Windows import points outside file sections");
  };

  const address = file.readUInt32LE(optional + 120);
  const bytes = file.readUInt32LE(optional + 124);
  if (address === 0) return [];
  const table = offset(address);
  const names = new Set();
  for (let i = table; i + 20 <= table + bytes; i += 20) {
    const name = file.readUInt32LE(i + 12);
    if (name === 0) return [...names].sort();
    const start = offset(name);
    const end = file.indexOf(0, start);
    assert.ok(end > start && end - start <= 260, "invalid PE import name");
    const imported = file.toString("ascii", start, end).toLowerCase();
    assert.match(imported, /^[a-z0-9_.-]+\.dll$/);
    if (CRT.test(imported)) names.add(imported);
  }
  throw Error("unterminated PE import table");
}

function manifest(packageRoot) {
  return path.join(packageRoot, "share/desktop-companion/build.json");
}

function redistDirectory(architecture, primary) {
  const vswhere = path.join(process.env["ProgramFiles(x86)"], "Microsoft Visual Studio/Installer/vswhere.exe");
  const target = architecture === "aarch64" ? "arm64" : "x64";
  const result = spawnSync(vswhere, ["-products", "*", "-find", "VC/Redist/MSVC/*/" + target + "/Microsoft.VC*.CRT/" + primary], {
    encoding: "utf8",
  });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, result.stderr);
  const files = result.stdout.trim().split(/\r?\n/).filter(Boolean);
  assert.ok(files.length, "Visual Studio redistributable files are missing for " + target);
  return path.dirname(files[0]);
}

function hash(file) {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function stage(packageRoot, architecture) {
  assert.ok(["aarch64", "x86_64"].includes(architecture));
  const bin = path.join(packageRoot, "bin");
  const exe = path.join(bin, "desktop-companion.exe");
  const initial = imports(exe);
  const runtime = {};
  if (initial.length) {
    const directory = redistDirectory(architecture, initial[0]);
    const pending = new Set(initial);
    for (const name of pending) {
      const source = path.join(directory, name);
      verifyMachine(source, architecture);
      const output = path.join(bin, name);
      fs.copyFileSync(source, output);
      runtime[name] = hash(output);
      for (const dependency of imports(source)) pending.add(dependency);
    }
  }
  const file = manifest(packageRoot);
  const metadata = JSON.parse(fs.readFileSync(file, "utf8"));
  fs.writeFileSync(file, JSON.stringify({ ...metadata, vcRuntime: runtime }, null, 2) + "\n");
}

function verify(packageRoot, architecture) {
  const bin = path.join(packageRoot, "bin");
  const actual = new Set(imports(path.join(bin, "desktop-companion.exe")));
  const { vcRuntime } = JSON.parse(fs.readFileSync(manifest(packageRoot), "utf8"));
  assert.ok(vcRuntime && typeof vcRuntime === "object" && !Array.isArray(vcRuntime), "missing VC runtime provenance");
  for (const name of actual) {
    const file = path.join(bin, name);
    assert.ok(fs.lstatSync(file).isFile(), "expected a regular runtime DLL");
    verifyMachine(file, architecture);
    assert.equal(hash(file), vcRuntime[name], "VC runtime hash mismatch for " + name);
    for (const dependency of imports(file)) actual.add(dependency);
  }
  assert.deepEqual(Object.keys(vcRuntime).sort(), [...actual].sort());
  assert.deepEqual(fs.readdirSync(bin).sort(), ["desktop-companion.exe", ...actual].sort());
}

if (require.main === module) stage(...process.argv.slice(2));
module.exports = { imports, verify, verifyMachine };
