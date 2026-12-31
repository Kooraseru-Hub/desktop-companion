"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const loader = "source/packaging/targets.cjs";

function stat(file) {
  try { return fs.lstatSync(file); }
  catch (error) { if (error.code === "ENOENT") return null; throw error; }
}
function directories(directory) {
  const info = stat(directory);
  if (!info) return [];
  if (!info.isDirectory()) throw Error("Expected a regular host directory: " + directory);
  return fs.readdirSync(directory, { withFileTypes: true }).filter(entry => {
    if (entry.isSymbolicLink()) throw Error("Host entries cannot be symlinks: " + path.join(directory, entry.name));
    return entry.isDirectory();
  }).map(entry => path.join(directory, entry.name)).sort();
}
function regular(file) {
  const info = stat(file);
  if (!info) return false;
  if (!info.isFile()) throw Error("Expected a regular host file: " + file);
  return true;
}

function validateDirectory(file) {
  const info = stat(file);
  if (info && !info.isDirectory()) throw Error("Expected a regular host directory: " + file);
}

function layout(root = process.cwd()) {
  const source = path.join(root, "source");
  validateDirectory(source);
  const legacy = directories(path.join(root, "source", "hosts"));
  const canonical = directories(path.join(root, "hosts")).flatMap(host =>
    directories(path.join(host, "targets"))).filter(target => regular(path.join(target, "target.json")));
  if (canonical.length && legacy.length) throw Error("Conflicting legacy and host-owned target layouts");
  if (canonical.length) {
    validateDirectory(path.join(source, "packaging"));
    if (!regular(path.join(root, "source", "packaging", "targets.cjs")))
      throw Error("Host-owned targets require " + loader);
    return "canonical";
  }
  return legacy.length ? (legacy.map(host => regular(path.join(host, "ci.json"))).some(Boolean) ? "legacy-native" : "legacy") : "none";
}

function canonical(root, ...args) {
  return execFileSync(process.execPath, [loader, ...args], {
    cwd: root, encoding: "utf8", maxBuffer: 1024 * 1024, stdio: ["ignore", "pipe", "inherit"],
  });
}

function catalog(root) {
  const rows = JSON.parse(canonical(root, "matrix"));
  if (!Array.isArray(rows)) throw Error("Invalid product target matrix");
  return rows;
}

module.exports = { layout, canonical, catalog, loader };
if (require.main === module) process.stdout.write(layout() + "\n");
