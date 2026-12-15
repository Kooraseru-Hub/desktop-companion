"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const { spawn } = require("node:child_process");
const path = require("node:path");
const { workers } = require("../../dependencies/managed/packages/ci-packages/native/cache.cjs");

function execute(program, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(program, args, { stdio: "inherit" });
    child.once("error", reject);
    child.once("close", (code, signal) => {
      if (code === 0) resolve();
      else reject(new Error(program + " failed: " + (signal || code)));
    });
  });
}

async function prepare(env = process.env) {
  assert.equal(process.platform, "win32");
  const expected = env.CI_HOST_ARCHITECTURE;
  assert.equal(process.arch, expected === "aarch64" ? "arm64" : "x64");
  const policy = Object.fromEntries([...fs.readFileSync(env.CI_HOST_POLICY, "utf8").matchAll(/^([a-z_]+)\s*=\s*"([^"\r\n]+)"\s*$/gm)].map(m => [m[1], m[2]]));
  assert.equal(policy.target, expected + "-pc-windows-msvc");
  assert.match(policy.rust_version, /^\d+\.\d+\.\d+$/);
  const toolchain = policy.rust_version + "-" + policy.target;
  const results = await Promise.allSettled([
    execute("rustup", ["toolchain", "install", toolchain, "--profile", "minimal", "--component", "rustfmt", "--component", "clippy"]),
    execute(process.execPath, ["dependencies/packages/core/dependencyLoader/index.ts", "--only", "luau.lune", "--exec", "luau.lune", "--version"]),
  ]);
  const errors = results.filter(result => result.status === "rejected").map(result => result.reason);
  if (errors.length) throw new AggregateError(errors, "Native preparation failed");
  assert.ok(env.GITHUB_PATH, "native preparation needs GITHUB_PATH");
  fs.appendFileSync(env.GITHUB_PATH, path.resolve("dependencies/managed/bin/lune") + "\n");
  const jobs = workers(os.availableParallelism(), os.totalmem());
  console.log("Cargo workers: " + jobs);
  assert.ok(env.GITHUB_ENV, "native preparation must run in a CI job");
  fs.appendFileSync(env.GITHUB_ENV, "RUSTUP_TOOLCHAIN=" + toolchain + "\nCARGO_BUILD_JOBS=" + jobs + "\n");
}
if (require.main === module) prepare().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
module.exports = { prepare };
