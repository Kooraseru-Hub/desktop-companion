"use strict";

// Standalone mirror of CI-Packages packages/repository/config-path.cjs.
// Keep the core in sync when changing the pinned CI-Packages revision.

const fs = require("node:fs");
const path = require("node:path");

const layouts = [".github/config", "config"];
const records = ["template.json", "targets.toml", "branches", "issues", "projects", "publishing", "reports", "rulesets"];

function relativePath(value) {
  if (typeof value !== "string" || !value || /[\\:\x00-\x1f\x7f]/.test(value) ||
      value.split("/").some(part => !part || part === "." || part === ".."))
    throw Error("Invalid repository path: " + value);
  return value;
}

// Inspect each component so dangling links and links to files inside the
// checkout cannot turn a malformed declaration into an absent declaration.
function entry(root, relative, kind, optional = false) {
  const parts = relativePath(relative).split("/");
  let current = root;
  for (const [index, part] of parts.entries()) {
    current = path.join(current, part);
    let stat;
    try { stat = fs.lstatSync(current); }
    catch (error) {
      if (optional && error.code === "ENOENT") return null;
      throw error;
    }
    const expected = index === parts.length - 1 ? kind : "directory";
    if (stat.isSymbolicLink() || (expected === "directory" && !stat.isDirectory()) ||
        (expected === "file" && !stat.isFile()))
      throw Error("Expected a regular repository " + expected + ": " + relative);
  }
  return current;
}

function configBase(root = process.cwd()) {
  const present = layouts.filter(layout => {
    if (!entry(root, layout, "directory", true)) return false;
    return records.map(record => entry(root, layout + "/" + record,
      record.includes(".") ? "file" : "directory", true)).some(Boolean);
  });
  if (present.length > 1) throw Error("Conflicting GitHub configuration layouts: " + present.join(", "));
  return present[0] ?? layouts[0];
}

function configEntry(root, relative, kind = "file", optional = false) {
  return entry(root, configBase(root) + "/" + relativePath(relative), kind, optional);
}

// Explicit legacy inputs are permitted in a legacy repository. Other explicit
// inputs (for example a package's own test configuration) remain supported.
function explicitEntry(root, value, base = configBase(root)) {
  if (!value) throw Error("Missing explicit repository configuration path");
  const input = path.isAbsolute(value)
    ? path.relative(path.resolve(root), value).split(path.sep).join("/")
    : value;
  const relative = relativePath(input.replace(/^\.\//, ""));
  if (layouts.some(layout => layout !== base && relative.startsWith(layout + "/")))
    throw Error("Configuration path belongs to the inactive layout: " + relative);
  return entry(root, relative, "file");
}

module.exports = { configBase, configEntry, entry, explicitEntry };

if (require.main === module) {
  const [name, kind = "file", optional] = process.argv.slice(2);
  const root = process.cwd();
  const resolved = name === "--explicit" ? explicitEntry(root, kind)
    : name ? configEntry(root, name, kind, optional === "--optional") : configBase(root);
  if (resolved) process.stdout.write(path.relative(root, path.resolve(root, resolved)).split(path.sep).join("/") + "\n");
}
