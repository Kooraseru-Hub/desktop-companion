"use strict";
// Discover native host tests from tracked host contracts.
const fs = require("node:fs");
const path = require("node:path");
const ROOT = path.resolve(__dirname, "../../../..");
const VALID = /^[a-z][a-z0-9-]*$/;

function hosts(root = ROOT) {
  const directory = path.join(root, "source/hosts");
  if (!fs.existsSync(directory)) return [];
  if (!fs.lstatSync(directory).isDirectory()) throw Error("Expected a regular host directory: " + directory);
  const found = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (entry.isSymbolicLink()) throw Error("Host entries cannot be symlinks: " + entry.name);
    if (!entry.isDirectory()) continue;
    if (!VALID.test(entry.name)) throw Error("Invalid host identity: " + entry.name);
    const base = path.join(directory, entry.name);
    const contract = path.join(base, "host.toml");
    const initializer = path.join(base,"init.luau");
    if (!fs.existsSync(contract) || !fs.existsSync(initializer) || !fs.lstatSync(contract).isFile() || !fs.lstatSync(initializer).isFile())
      throw new Error("Incomplete host contract: " + entry.name);
    const source = fs.readFileSync(contract, "utf8");
    if (!fs.existsSync(path.join(base, "ci.json")) && !source.includes('build/artifacts/application/' + entry.name + '.exe'))
      throw new Error("Unexpected host artifact: " + entry.name);
    found.push(entry.name);
  }
  return found.sort();
}

function nativeTest(root, target) {
  const source = fs.readFileSync(path.join(root, "source/hosts", target, "host.toml"), "utf8");
  const fields = Object.fromEntries(
    [...source.matchAll(/^([a-z_]+)\s*=\s*"([^"\r\n]+)"\s*$/gm)].map(match => [match[1], match[2]])
  );
  const runner = fields.test_runner, expected = fields.test_expected;
  if (!runner || !/^(?:windows-latest|windows-11-arm|windows-2025|windows-11-vs2026-arm)$/.test(runner) ||
      !expected || /[\r\n]/.test(expected)) {
    throw new Error("Invalid native test runner/expectation for " + target);
  }
  return { runner, expected };
}

function matrix(root=ROOT) {
  const declared = new Map(require("./native-contract.cjs").matrix(root).map(host => [host.id, host]));
  return hosts(root).map(id=>{
    if (declared.has(id)) return declared.get(id);
    const {runner,expected}=nativeTest(root,id);
    return {id,runner,file:id+".exe",expected:["Hello from the shared C application!",expected]};
  });
}
module.exports={hosts,nativeTest,matrix};
if(require.main===module)process.stdout.write(JSON.stringify(matrix())+"\n");
