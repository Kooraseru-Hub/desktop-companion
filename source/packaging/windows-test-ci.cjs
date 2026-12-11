"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

function invoke(program, args) {
  const result = spawnSync(program, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, program + " failed");
}

function run(env = process.env) {
  assert.equal(process.platform, "win32");
  if (env.CI_HOST_ARCHITECTURE === "aarch64" || env.CI_HOST_RUNNER_OVERRIDE)
    invoke("pwsh", ["-NoProfile", "-Command", "$system = Get-CimInstance Win32_OperatingSystem; if ($system.ProductType -ne 1 -or [int]$system.BuildNumber -lt 22000) { throw 'Expected a Windows 11 desktop runner' }"]);
  const archive = path.resolve("build/downloaded-native", env.CI_HOST_FILE);
  const output = "build/native-package";
  fs.mkdirSync(output, { recursive: true });
  invoke("tar.exe", ["-xf", archive, "-C", output]);
  invoke(process.execPath, ["source/packaging/test-windows.cjs", output, env.CI_HOST_ARCHITECTURE, env.CI_HOST_BENCHMARK, archive]);
}
if (require.main === module) run();
module.exports = { run };
