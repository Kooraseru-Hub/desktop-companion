"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { performance } = require("node:perf_hooks");
const { matrix } = require("./native-contract.cjs");
const { loader }=require("../../../../dependencies/packages/core/hostRunner/layout.cjs");

function run(operation, root = path.resolve(__dirname, "../../../.."), environment = process.env) {
  assert.ok(["prepare", "build", "test"].includes(operation), "unknown native operation");
  const host = matrix(root).find(entry => entry.id === environment.CI_HOST_TARGET);
  assert.ok(host, "unknown native host target");
  const env = {
    ...environment,
    CI_BUILD_TARGET: host.target,
    CI_HOST_ARCHITECTURE: host.architecture,
    CI_HOST_POLICY: host.policy,
    CI_HOST_ARTIFACT: host.artifact,
    CI_HOST_FILE: host.file,
    CI_HOST_BENCHMARK: "build/native-benchmark",
  };
  if (operation === "prepare" && env.GITHUB_ENV) {
    const image = (env.ImageVersion || env.ImageOS || os.release()).replace(/[^\w.-]/g, "_");
    fs.appendFileSync(env.GITHUB_ENV, "NATIVE_RUNNER_IMAGE=" + image + "\n");
  }
  if (operation === "build" && host.diagnostics)
    fs.rmSync(path.join(root, host.diagnostics), { recursive: true, force: true });
  const [program, ...arguments_] = host.contract === "canonical"
    ? [process.execPath, loader, "run", "--target", host.target, operation]
    : host[operation];
  const started = new Date().toISOString();
  const start = performance.now();
  const result = spawnSync(program, arguments_, { cwd: root, env, stdio: "inherit", shell: false });
  if (operation === "build" && host.diagnostics) {
    const output = path.join(root, host.diagnostics);
    fs.mkdirSync(output, { recursive: true });
    fs.writeFileSync(path.join(output, "native-build.json"), JSON.stringify({
      version: 1, target: host.id, started, elapsedMs: performance.now() - start,
      ...require(path.join(root, "dependencies/managed/packages/ci-packages/native/cache.cjs")).cacheState(environment.CI_NATIVE_CACHE_HIT, environment.CI_NATIVE_CACHE_MATCHED_KEY),
      runnerImage: environment.NATIVE_RUNNER_IMAGE || null,
      revision: environment.GITHUB_SHA || null, status: result.status, signal: result.signal,
      workers: environment.CARGO_BUILD_JOBS ? Number(environment.CARGO_BUILD_JOBS) : null,
    }, null, 2) + "\n");
  }
  if (result.error) throw result.error;
  assert.equal(result.status, 0, operation + " failed: " + host.id);
  if (operation === "build")
    assert.ok(fs.lstatSync(path.join(root, host.artifact)).isFile(), "declared application artifact missing");
  if (operation === "test" && host.benchmark)
    assert.ok(fs.lstatSync(path.join(root, env.CI_HOST_BENCHMARK, "result.json")).isFile(), "declared benchmark result missing");
}

if (require.main === module) run(process.argv[2]);
module.exports = { run };
