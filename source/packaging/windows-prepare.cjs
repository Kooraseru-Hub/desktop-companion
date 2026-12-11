"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const { spawnSync } = require("node:child_process");
const path = require("node:path");
const { workers } = require("../../dependencies/managed/packages/native-ci/cache.cjs");

function prepare(env = process.env) {
  assert.equal(process.platform, "win32");
  const expected = env.CI_HOST_ARCHITECTURE;
  assert.equal(process.arch, expected === "aarch64" ? "arm64" : "x64");
  const policy = Object.fromEntries([...fs.readFileSync(env.CI_HOST_POLICY, "utf8").matchAll(/^([a-z_]+)\s*=\s*"([^"\r\n]+)"\s*$/gm)].map(m => [m[1], m[2]]));
  assert.equal(policy.target, expected + "-pc-windows-msvc");
  assert.match(policy.rust_version, /^\d+\.\d+\.\d+$/);
  const toolchain = policy.rust_version + "-" + policy.target;
  const result = spawnSync("rustup", ["toolchain", "install", toolchain, "--profile", "minimal", "--component", "rustfmt", "--component", "clippy"], { stdio: "inherit" });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, "Rust toolchain installation failed");
  const jobs = workers(os.availableParallelism(), os.totalmem());
  for (const [program, args] of [
    [process.execPath, ["dependencies/packages/core/dependencyLoader/index.ts", "--bridges-only"]],
    ["pwsh", ["-NoProfile", "-File", path.resolve("source/packaging/setup-lune.ps1")]],
  ]) {
    const step = spawnSync(program, args, { stdio: "inherit" });
    if (step.error) throw step.error;
    assert.equal(step.status, 0, "Native preparation failed: " + program);
  }
  console.log("Cargo workers: " + jobs);
  assert.ok(env.GITHUB_ENV, "native preparation must run in a CI job");
  fs.appendFileSync(env.GITHUB_ENV, "RUSTUP_TOOLCHAIN=" + toolchain + "\nCARGO_BUILD_JOBS=" + jobs + "\n");
}
if (require.main === module) prepare();
module.exports = { prepare };
