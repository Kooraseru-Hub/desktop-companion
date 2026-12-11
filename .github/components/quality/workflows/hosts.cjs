"use strict";

const fs = require("node:fs");
const path = require("node:path");
const ROOT = path.resolve(__dirname, "../../../..");
const ARCHITECTURES = { aarch64: "arm64", x86_64: "x64" };
const RUNNERS = { aarch64: "windows-11-arm", x86_64: "windows-2025" };

function quotedFields(file) {
  const source = fs.readFileSync(file, "utf8");
  return Object.fromEntries(
    [...source.matchAll(/^([a-z_]+)\s*=\s*"([^"\r\n]+)"\s*$/gm)].map(match => [match[1], match[2]])
  );
}

function matrix(root = ROOT) {
  const directory = path.join(root, "source/hosts");
  if (!fs.existsSync(directory)) return [];
  if (!fs.lstatSync(directory).isDirectory()) throw Error("Expected a regular host directory: " + directory);

  const targets = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.isSymbolicLink()) throw Error("Host entries cannot be symlinks: " + entry.name);
    if (!entry.isDirectory()) continue;
    const base = path.join(directory, entry.name);
    const contract = path.join(base, "host.toml");
    const initializer = path.join(base, "init.luau");
    if (![contract, initializer].every(file => fs.existsSync(file) && fs.lstatSync(file).isFile()))
      throw Error("Incomplete host contract: " + entry.name);

    const { architecture } = quotedFields(contract);
    if (!Object.hasOwn(ARCHITECTURES, architecture) || entry.name !== "windows-" + ARCHITECTURES[architecture])
      throw Error("Invalid Windows host identity or architecture: " + entry.name);

    const file = entry.name + ".zip";
    const artifact = 'artifacts = ["build/artifacts/application/' + file + '"]';
    if (!fs.readFileSync(contract, "utf8").split(/\r?\n/).includes(artifact))
      throw Error("Unexpected host artifact: " + entry.name);

    const policyFile = path.join(root, "hosts/windows/targets", architecture, "build.toml");
    const { runner, target, rust_version: rust } = quotedFields(policyFile);
    if (runner !== RUNNERS[architecture] || target !== architecture + "-pc-windows-msvc" || !/^\d+\.\d+\.\d+$/.test(rust))
      throw Error("Invalid Windows build policy: " + entry.name);

    targets.push({
      id: entry.name, architecture, runner, file,
      target: "windows-" + architecture, rust, toolchain: rust + "-" + target,
    });
  }
  return targets.sort((a, b) => a.id.localeCompare(b.id, "en"));
}

module.exports = { matrix };
if (require.main === module) process.stdout.write(JSON.stringify(matrix()) + "\n");
