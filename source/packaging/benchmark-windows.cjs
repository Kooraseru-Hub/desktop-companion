"use strict";

// Run on a real, interactive Windows 11 desktop. Never treat these local
// measurements as GitHub Actions evidence or as a cross-machine comparison.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { verifyMachine, verifyResources, verifyProvenance, packageBytes } = require("./test-windows.cjs");

const ROOT = path.resolve(__dirname, "../..");
const SCENARIOS = new Set(["static", "idle", "roaming"]);

function metrics(profile, process) {
  const values = {
    "windows.startup.capture.ms": profile.startup_first_capture_ms,
    "windows.model-load.ms": profile.model_load_ms,
    "windows.capture.fps": profile.capture_fps,
    "windows.capture.interval.p95.ms": profile.capture_interval_p95_ms,
    "windows.capture.interval.p99.ms": profile.capture_interval_p99_ms,
    "windows.render.mean.ms": profile.render_ms_per_update,
    "windows.render.p95.ms": profile.render_p95_ms,
    "windows.render.p99.ms": profile.render_p99_ms,
    "windows.presentation.mean.ms": profile.presentation_ms_per_upload,
    "windows.cpu.one-core.percent": process.cpu_one_core_percent,
    "windows.memory.working-set.bytes": process.sampled_peak_working_set_bytes,
    "windows.memory.private.bytes": process.sampled_peak_private_bytes,
  };
  assert.ok(profile.captures >= 30 && profile.presents >= 10 && profile.capture_interval_samples >= 20 && profile.render_samples >= 20, "insufficient actual rendered frames");
  assert.ok(process.samples >= 2, "insufficient process samples");
  assert.ok(Object.values(values).every(value => typeof value === "number" && Number.isFinite(value) && value > 0), "incomplete or invalid desktop metrics");
  return values;
}

function invoke(program, args, options) {
  const result = spawnSync(program, args, { ...options, encoding: "utf8", timeout: options.timeout || 180000 });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, String(result.stderr || result.stdout || result.signal));
  return result.stdout.trim();
}

function run(packageRoot, output, revision, scenario = "idle", count = "5", duration = "30") {
  assert.equal(process.platform, "win32", "local Windows desktop required");
  assert.ok(["arm64", "x64"].includes(process.arch));
  assert.match(revision, /^[a-f0-9]{40}$/, "supply the exact packaged source commit");
  assert.ok(SCENARIOS.has(scenario), "scenario must be static, idle or roaming");
  const trials = Number(count), seconds = Number(duration);
  assert.ok(Number.isInteger(trials) && trials >= 3 && trials <= 20);
  assert.ok(Number.isInteger(seconds) && seconds >= 15 && seconds <= 120);
  const system = invoke("pwsh", ["-NoProfile", "-Command", "$s=Get-CimInstance Win32_OperatingSystem; if ($s.ProductType -ne 1 -or [int]$s.BuildNumber -lt 22000 -or -not [Environment]::UserInteractive) { throw 'Windows 11 interactive desktop required' }; $s.BuildNumber"], {});
  const started = new Date().toISOString(), runId = String(Date.now());
  packageRoot = path.resolve(packageRoot);
  output = path.resolve(output);
  assert.ok(!fs.existsSync(output), "choose a fresh benchmark output directory");
  const executable = path.join(packageRoot, "bin/desktop-companion.exe");
  verifyMachine(executable, process.arch === "arm64" ? "aarch64" : "x86_64");
  verifyResources(packageRoot);
  const provenance = verifyProvenance(packageRoot, process.arch === "arm64" ? "aarch64" : "x86_64", revision);
  fs.mkdirSync(output, { recursive: true });
  const executableSha256 = createHash("sha256").update(fs.readFileSync(executable)).digest("hex");
  const resourcesSha256 = createHash("sha256").update(fs.readFileSync(path.join(packageRoot, "share/desktop-companion/resources/manifest.json"))).digest("hex");
  const metadata = {
    version: 1, kind: "local-desktop", runId, revision, scenario, seconds, started,
    architecture: process.arch, windowsBuild: system, cpu: os.cpus()[0]?.model,
    logicalProcessors: os.availableParallelism(), ramBytes: os.totalmem(), executableSha256, resourcesSha256,
    packageBytes: packageBytes(packageRoot), toolchain: provenance.toolchain, frameLimit: 60, trials: [],
  };
  function trial(index, warmup) {
    const work = fs.mkdtempSync(path.join(os.tmpdir(), "desktop-companion-profile-"));
    const destination = path.join(output, warmup ? "warmup" : "trial-" + index);
    fs.mkdirSync(destination);
    const env = { ...process.env, DESKTOP_COMPANION_DATA: path.join(work, "data"), XDG_RUNTIME_DIR: path.join(work, "runtime"), DESKTOP_COMPANION_PROFILE: path.join(work, "profile.json") };
    delete env.DESKTOP_COMPANION_RESOURCES;
    try {
      const settings = JSON.stringify({ visible: true, tracking: false, roaming: scenario === "roaming", foot_ik: false, frame_limit: 60 });
      invoke(executable, ["--preference-set", "platform.windows", settings], { cwd: work, env });
      invoke("pwsh", ["-NoProfile", "-File", path.join(ROOT, "source/packaging/profile-windows.ps1"),
        "-Executable", executable, "-WorkingDirectory", work, "-Seconds", String(seconds),
        ...(scenario === "static" ? ["-StaticPose"] : [])], { cwd: ROOT, env, timeout: (seconds + 100) * 1000 });
      const profile = JSON.parse(fs.readFileSync(path.join(work, "profile.json"), "utf8"));
      const measured = JSON.parse(fs.readFileSync(path.join(work, "process.json"), "utf8").replace(/^\uFEFF/, ""));
      assert.ok(fs.statSync(path.join(work, "frame.png")).size > 0, "no frame capture");
      const values = metrics(profile, measured);
      if (!warmup) metadata.trials.push({ trial: index, samples: [{ side: "head", metrics: values }] });
    } finally {
      for (const name of ["frame.png", "profile.json", "process.json", "stdout.log", "stderr.log"]) {
        const file = path.join(work, name);
        if (fs.existsSync(file)) fs.copyFileSync(file, path.join(destination, name));
      }
      fs.rmSync(work, { recursive: true, force: true });
    }
  }
  trial(0, true);
  for (let i = 1; i <= trials; i++) trial(i, false);
  fs.writeFileSync(path.join(output, "local-evidence.json"), JSON.stringify(metadata, null, 2) + "\n");
  // The existing renderer accepts numeric run identifiers. This is a LOCAL
  // execution identifier, never a GitHub run ID; do not upload as trusted CI evidence.
  fs.writeFileSync(path.join(output, "result.json"), JSON.stringify({
    version: 1, scope: "source", repository: "Kooraseru-Hub/desktop-companion",
    head: revision, run: runId, attempt: "1", engine: "Windows local desktop " + process.arch + " " + scenario,
    started, trials: metadata.trials,
  }, null, 2) + "\n");
}
if (require.main === module) run(...process.argv.slice(2));
module.exports = { metrics };
