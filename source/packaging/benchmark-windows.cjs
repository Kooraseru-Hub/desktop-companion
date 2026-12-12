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
const SCENARIOS = new Set(["static", "idle", "roaming", "gpu", "soak"]);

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

function summarizeGpu(measured) {
  assert.equal(measured.gpu_requested, true);
  assert.ok(!measured.gpu_error, "GPU counters unavailable: " + measured.gpu_error);
  assert.ok(Array.isArray(measured.gpu_samples) && measured.gpu_samples.length >= 3, "insufficient per-process GPU samples");
  const maxima = measured.gpu_samples.map(sample => {
    assert.ok(Array.isArray(sample.engines) && sample.engines.length);
    const values = sample.engines.map(engine => engine.percent);
    assert.ok(values.every(n => typeof n === "number" && Number.isFinite(n) && n >= 0 && n <= 100));
    return Math.max(...values);
  });
  return { samples: maxima.length, mean_busiest_engine_percent: maxima.reduce((a, b) => a + b, 0) / maxima.length, peak_busiest_engine_percent: Math.max(...maxima) };
}

function summarizeSoak(measured, durationSeconds) {
  assert.ok(Array.isArray(measured.series) && measured.series.length >= 20, "insufficient soak memory samples");
  const series = measured.series.filter(s => s.elapsed_ms >= Math.min(30, durationSeconds / 10) * 1000);
  assert.ok(series.length >= 20 && series.every(s => [s.elapsed_ms, s.working_set_bytes, s.private_bytes].every(n => typeof n === "number" && Number.isFinite(n) && n > 0)));
  const window = Math.max(5, Math.floor(series.length / 10));
  const median = values => {
    const sorted = values.slice().sort((a, b) => a - b);
    const i = Math.floor(sorted.length / 2);
    return sorted.length % 2 ? sorted[i] : (sorted[i - 1] + sorted[i]) / 2;
  };
  const result = { samples: series.length, early_ms: series[0].elapsed_ms, late_ms: series.at(-1).elapsed_ms };
  for (const key of ["working_set_bytes", "private_bytes"]) {
    const first = median(series.slice(0, window).map(s => s[key]));
    const last = median(series.slice(-window).map(s => s[key]));
    result[key] = { early_median: first, late_median: last, change: last - first };
  }
  return result;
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
  assert.ok(SCENARIOS.has(scenario), "scenario must be static, idle, roaming, gpu or soak");
  const trials = Number(count), seconds = Number(duration);
  assert.ok(Number.isInteger(trials) && trials >= (scenario === "soak" ? 1 : 3) && trials <= 20);
  assert.ok(Number.isInteger(seconds) && seconds >= (scenario === "soak" ? 120 : 15) && seconds <= (scenario === "soak" ? 1800 : 120));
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
    packageBytes: packageBytes(packageRoot), toolchain: provenance.toolchain, frameLimit: 60, trials: [], diagnostics: [],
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
      const trialSeconds = warmup && scenario === "soak" ? 30 : seconds;
      invoke("pwsh", ["-NoProfile", "-File", path.join(ROOT, "source/packaging/profile-windows.ps1"),
        "-Executable", executable, "-WorkingDirectory", work, "-Seconds", String(trialSeconds),
        ...(scenario === "static" ? ["-StaticPose"] : []),
        ...(scenario === "gpu" ? ["-GpuCounters"] : [])], { cwd: ROOT, env, timeout: (trialSeconds + 100) * 1000 });
      const profile = JSON.parse(fs.readFileSync(path.join(work, "profile.json"), "utf8"));
      const measured = JSON.parse(fs.readFileSync(path.join(work, "process.json"), "utf8").replace(/^\uFEFF/, ""));
      assert.ok(fs.statSync(path.join(work, "frame.png")).size > 0, "no frame capture");
      const values = metrics(profile, measured);
      if (scenario === "gpu") {
        const gpu = summarizeGpu(measured);
        // Preserve legitimate zero utilization in raw diagnostics. The shared
        // renderer requires strictly positive values, so chart only nonzero data.
        if (!warmup) metadata.diagnostics.push({ trial: index, gpu });
      }
      if (scenario === "soak" && !warmup) {
        const soak = summarizeSoak(measured, trialSeconds);
        metadata.diagnostics.push({ trial: index, soak });
        values["windows.soak.private.early.bytes"] = soak.private_bytes.early_median;
        values["windows.soak.private.late.bytes"] = soak.private_bytes.late_median;
        values["windows.soak.working.early.bytes"] = soak.working_set_bytes.early_median;
        values["windows.soak.working.late.bytes"] = soak.working_set_bytes.late_median;
      }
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
  if (scenario === "gpu" && metadata.diagnostics.every(d => d.gpu.mean_busiest_engine_percent > 0)) {
    for (const [i, diagnostic] of metadata.diagnostics.entries()) {
      const values = metadata.trials[i].samples[0].metrics;
      values["windows.gpu.busiest.mean.percent"] = diagnostic.gpu.mean_busiest_engine_percent;
      values["windows.gpu.busiest.peak.percent"] = diagnostic.gpu.peak_busiest_engine_percent;
    }
  }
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
module.exports = { metrics, summarizeGpu, summarizeSoak };
