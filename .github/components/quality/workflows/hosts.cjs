"use strict";

// Consumer-owned commands, runner policies and cache inputs.
const fs = require("node:fs");
const path = require("node:path");
const { createHash } = require("node:crypto");
const ROOT = path.resolve(__dirname, "../../../..");
const ARCH = { aarch64: "arm64", x86_64: "x64" };
const RUNNER = /^(?:ubuntu-(?:latest|\d{2}\.\d{2})(?:-arm)?|windows-(?:latest|20\d{2}|11-arm|11-vs2026-arm)|macos-(?:latest|\d{2})(?:-large|-xlarge|-intel)?)$/;

function regular(root, relative) {
  if (typeof relative !== "string" || !relative.split("/").every(part => /^[\w.-]+$/.test(part) && part !== "." && part !== ".."))
    throw Error("Unsafe native host path: " + relative);
  let file = root;
  for (const part of relative.split("/")) {
    file = path.join(file, part);
    if (fs.lstatSync(file).isSymbolicLink()) throw Error("Native host path cannot traverse a symlink: " + relative);
  }
  if (!fs.lstatSync(file).isFile()) throw Error("Expected a regular native host file: " + relative);
  return file;
}

function quotedFields(file) {
  return Object.fromEntries([...fs.readFileSync(file, "utf8").matchAll(/^([a-z_]+)\s*=\s*"([^"\r\n]+)"\s*$/gm)].map(m => [m[1], m[2]]));
}

function command(value, label) {
  if (!Array.isArray(value) || !value.length || !/^[a-zA-Z0-9_.-]+$/.test(value[0]) ||
      value.some(arg => typeof arg !== "string" || !arg.length || /[\u0000\r\n]/.test(arg)))
    throw Error("Invalid native host " + label + " command");
  return value;
}

function cache(root, specification, policy, id) {
  if (specification === undefined) return { cache_paths: "", cache_key: "" };
  const { paths, inputs } = specification;
  if (!Array.isArray(paths) || !paths.length || !paths.every(p => typeof p === "string" &&
      /^(?:build\/temp\/|~\/)[\w./-]+$/.test(p) && !p.split("/").some(part => part === ".." || part === ".")) ||
      !Array.isArray(inputs) || !inputs.length || !inputs.every(p => typeof p === "string" && /^[\w./*-]+$/.test(p) && !p.split("/").includes("..") && !p.startsWith("/")))
    throw Error("Invalid native cache declaration: " + id);
  const files = new Set([policy]);
  for (const pattern of inputs) {
    const matches = fs.globSync(pattern, { cwd: root, exclude: ["build/**", "dependencies/managed/**"] });
    if (!matches.length) throw Error("Native cache input matched no files: " + pattern);
    for (const file of matches) files.add(file.split(path.sep).join("/"));
  }
  const hash = createHash("sha256").update(JSON.stringify(specification));
  for (const file of [...files].sort()) {
    hash.update(file + "\0").update(fs.readFileSync(regular(root, file))).update("\0");
  }
  return { cache_paths: paths.join("\n"), cache_key: hash.digest("hex") };
}

function matrix(root = ROOT) {
  const directory = path.join(root, "source/hosts");
  if (!fs.existsSync(directory)) return [];
  if (!fs.lstatSync(directory).isDirectory()) throw Error("Expected a regular host directory: " + directory);
  const targets = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.isSymbolicLink()) throw Error("Host entries cannot be symlinks: " + entry.name);
    if (!entry.isDirectory()) continue;
    const id = entry.name;
    if (!/^[a-z][a-z0-9-]*$/.test(id) || id === "hostless") throw Error("Invalid native host identity: " + id);
    const prefix = "source/hosts/" + id + "/";
    for (const name of ["host.toml", "init.luau", "ci.json"]) {
      if (!fs.existsSync(path.join(root, prefix, name))) throw Error("Incomplete host contract: " + id + " (" + name + ")");
      regular(root, prefix + name);
    }
    const contract = regular(root, prefix + "host.toml");
    const { architecture } = quotedFields(contract);
    if (!Object.hasOwn(ARCH, architecture)) throw Error("Unsupported native architecture: " + id);
    const artifacts = fs.readFileSync(contract, "utf8").match(/^artifacts\s*=\s*(\[[^\r\n]+\])\s*$/m);
    const outputs = artifacts && JSON.parse(artifacts[1]);
    if (!Array.isArray(outputs) || outputs.length !== 1 ||
        typeof outputs[0] !== "string" || !/^build\/artifacts\/application\/[\w.-]+$/.test(outputs[0]) ||
        [".", ".."].includes(path.posix.basename(outputs[0])))
      throw Error("Expected one declared application artifact: " + id);
    const spec = JSON.parse(fs.readFileSync(regular(root, prefix + "ci.json"), "utf8"));
    if (spec.version !== 1 || typeof spec.target !== "string" || !/^[\w-]+$/.test(spec.target) ||
        typeof spec.requiresLune !== "boolean" || typeof spec.benchmark !== "boolean" ||
        (spec.runnerVariable !== undefined && !/^[A-Z][A-Z0-9_]*$/.test(spec.runnerVariable)) ||
        (spec.diagnostics !== undefined && !/^build\/temp\/[\w/-]+$/.test(spec.diagnostics)))
      throw Error("Invalid native CI contract: " + id);
    const { runner } = quotedFields(regular(root, spec.policy));
    if (!RUNNER.test(runner || "")) throw Error("Invalid GitHub-managed runner: " + id);
    targets.push({
      id, architecture, node_arch: ARCH[architecture], runner, runner_variable: spec.runnerVariable || "",
      target: spec.target, policy: spec.policy, artifact: outputs[0], file: path.posix.basename(outputs[0]),
      requires_lune: spec.requiresLune, benchmark: spec.benchmark, diagnostics: spec.diagnostics || "",
      prepare: command(spec.prepare, "prepare"), build: command(spec.build, "build"), test: command(spec.test, "test"),
      ...cache(root, spec.cache, spec.policy, id),
    });
  }
  return targets.sort((a, b) => a.id.localeCompare(b.id, "en"));
}

module.exports = { matrix };
if (require.main === module) process.stdout.write(JSON.stringify(matrix()) + "\n");
