"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

function record(directory, env) {
  const buildFile = path.join(directory, "native-build.json");
  if (!fs.existsSync(buildFile)) return;
  const build = JSON.parse(fs.readFileSync(buildFile, "utf8"));
  const cache = {
    restoreElapsedMs: Number(env.RESTORE_ELAPSED_MS) || null,
    saveElapsedMs: env.SAVE_STARTED_MS ? Date.now() - Number(env.SAVE_STARTED_MS) : null,
    saveOutcome: env.CACHE_SAVE_OUTCOME || null,
    persistentCheckOutcome: env.PERSISTENT_CHECK_OUTCOME || null,
    persistentRestoreOutcome: env.PERSISTENT_RESTORE_OUTCOME || null,
    persistentRemoteExists: env.PERSISTENT_REMOTE_EXISTS === "true",
    persistentPreflightMatch: env.PERSISTENT_PREFLIGHT_MATCH === "true",
    persistentExtractOutcome: env.PERSISTENT_EXTRACT_OUTCOME || null,
    persistentExtractMs: Number(env.PERSISTENT_EXTRACT_MS) || null,
    persistentRestoredBytes: Number(env.PERSISTENT_RESTORED_BYTES) || null,
    persistentPackMs: Number(env.PERSISTENT_PACK_MS) || null,
    persistentStagedBytes: Number(env.PERSISTENT_STAGED_BYTES) || null,
  };
  fs.writeFileSync(path.join(directory, "cache-transport.json"), JSON.stringify(cache, null, 2) + "\n");
  if (build.status !== 0) return;

  const operations = JSON.parse(fs.readFileSync(path.join(directory, "cargo-operations.json"), "utf8"));
  const prefix = build.target.startsWith("linux") ? "linux" : "windows";
  const metrics = { [prefix + ".native-build.ms"]: build.elapsedMs };
  for (const name of ["format", "test", "clippy", "build"]) {
    assert.equal(operations[name]?.ok, true, "Missing successful Cargo operation: " + name);
    metrics[prefix + ".cargo." + name + ".ms"] = operations[name].elapsedMs;
  }
  for (const name of ["qt", "plasma"]) {
    if (operations[name]?.ok && Number.isFinite(operations[name].elapsedMs) && operations[name].elapsedMs > 0)
      metrics[prefix + "." + name + ".ms"] = operations[name].elapsedMs;
  }
  if (cache.restoreElapsedMs !== null) metrics[prefix + ".cache.restore.ms"] = cache.restoreElapsedMs;
  if (cache.saveElapsedMs !== null && cache.saveOutcome === "success")
    metrics[prefix + ".cache.save.ms"] = cache.saveElapsedMs;
  if (cache.persistentExtractMs !== null) metrics[prefix + ".persistent.extract.ms"] = cache.persistentExtractMs;
  if (cache.persistentPackMs !== null) metrics[prefix + ".persistent.pack.ms"] = cache.persistentPackMs;
  assert.ok(Object.values(metrics).every(value => Number.isFinite(value) && value >= 0));
  const state = build.cacheExactHit ? "exact cache" : build.cacheRestored ? "prefix cache" : "cache miss";
  const engineLabel = build.target.startsWith("linux") ? "Linux hosted CI " : "Windows hosted CI ";
  const result = {
    version: 1, scope: "source", repository: env.GITHUB_REPOSITORY, head: build.revision,
    run: env.GITHUB_RUN_ID, attempt: env.GITHUB_RUN_ATTEMPT,
    engine: engineLabel + build.target + " " + state, started: build.started,
    trials: [{ trial: 1, samples: [{ side: "head", metrics }] }],
  };
  fs.writeFileSync(path.join(directory, "result.json"), JSON.stringify(result, null, 2) + "\n");
}

if (require.main === module) record(process.env.CI_HOST_DIAGNOSTICS, process.env);
module.exports = { record };
