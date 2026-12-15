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
const { verify: verifyRuntime } = require("./windows-runtime.cjs");

const ROOT = path.resolve(__dirname, "../..");
const SCENARIOS = new Set(["static", "idle", "roaming", "gpu", "soak"]);

function metrics(profile, process) {
  const values = {
    "windows.startup.capture.ms": profile.startup_first_capture_ms,
    "windows.startup.present.ms": profile.startup_first_present_ms,
    "windows.animation-load.ms": profile.animation_load_ms,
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
  assert.ok(profile.startup_first_present_ms >= profile.startup_first_capture_ms, "presentation predates capture");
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

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8").replace(/^\uFEFF/, ""));
}

function digest(file) {
  return createHash("sha256").update(fs.readFileSync(file)).digest("hex");
}

function readTrial(directory, scenario, seconds) {
  const profile = readJson(path.join(directory, "profile.json"));
  const sampled = readJson(path.join(directory, "process.json"));
  assert.ok(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]).equals(
    fs.readFileSync(path.join(directory, "frame.png")).subarray(0, 8)
  ), "missing PNG frame");
  assert.equal(profile.frame_limit, 60);
  assert.ok(sampled.elapsed_ms >= seconds * 1000, "process ended before its measured duration");
  const intervals = profile.capture_intervals_ms;
  for (const [samples, count] of [[intervals, profile.capture_interval_samples], [profile.render_durations_ms, profile.render_samples]]) {
    assert.ok(Array.isArray(samples) && samples.length === count &&
      samples.length <= 100000 && samples.every(n => Number.isFinite(n) && n > 0), "invalid frame timings");
  }
  const values = metrics(profile, sampled);
  const diagnostics = {};
  if (scenario === "gpu") diagnostics.gpu = summarizeGpu(sampled);
  if (scenario === "soak") {
    const soak = summarizeSoak(sampled, seconds);
    diagnostics.soak = soak;
    values["windows.soak.private.early.bytes"] = soak.private_bytes.early_median;
    values["windows.soak.private.late.bytes"] = soak.private_bytes.late_median;
    values["windows.soak.working.early.bytes"] = soak.working_set_bytes.early_median;
    values["windows.soak.working.late.bytes"] = soak.working_set_bytes.late_median;
  }
  return { values, diagnostics, intervals };
}

function bounds(scenario, trials, seconds) {
  assert.ok(SCENARIOS.has(scenario), "scenario must be static, idle, roaming, gpu or soak");
  assert.ok(Number.isInteger(trials) && trials >= (scenario === "soak" ? 1 : 3) && trials <= 20, "invalid trial count");
  assert.ok(Number.isInteger(seconds) && seconds >= (scenario === "soak" ? 120 : 15) && seconds <= (scenario === "soak" ? 1800 : 120), "invalid duration");
}

function packageIdentity(packageRoot, architecture, revision) {
  assert.ok(["arm64", "x64"].includes(architecture), "expected a native Windows architecture");
  const native = architecture === "arm64" ? "aarch64" : "x86_64";
  const executable = path.join(packageRoot, "bin/desktop-companion.exe");
  verifyMachine(executable, native);
  verifyResources(packageRoot);
  verifyRuntime(packageRoot, native);
  const provenance = verifyProvenance(packageRoot, native, revision);
  return {
    executableSha256: digest(executable),
    resourcesSha256: digest(path.join(packageRoot, "share/desktop-companion/resources/manifest.json")),
    provenanceSha256: digest(path.join(packageRoot, "share/desktop-companion/build.json")),
    packageBytes: packageBytes(packageRoot),
    toolchain: provenance.toolchain,
  };
}

function ingest(output, packageRoot, revision) {
  const evidence = readJson(path.join(output, "local-evidence.json"));
  assert.equal(evidence.version, 1);
  assert.equal(evidence.kind, "local-desktop");
  assert.match(revision, /^[a-f0-9]{40}$/);
  assert.equal(evidence.revision, revision);
  assert.equal(evidence.frameLimit, 60);
  assert.equal(evidence.processorArchitecture, evidence.architecture === "arm64" ? 12 : 9);
  assert.ok(Number.isInteger(evidence.windowsBuild) && evidence.windowsBuild >= 22000);
  assert.match(evidence.runId, /^[1-9][0-9]{0,19}$/);
  assert.ok(Number.isFinite(Date.parse(evidence.started)));
  const { scenario, seconds, trialCount } = evidence;
  bounds(scenario, trialCount, seconds);
  const identity = packageIdentity(packageRoot, evidence.architecture, revision);
  for (const [key, value] of Object.entries(identity)) assert.equal(evidence[key], value, key);
  readTrial(path.join(output, "warmup"), scenario, scenario === "soak" ? 30 : seconds);
  const raw = Array.from({ length: trialCount }, (_, i) => readTrial(path.join(output, "trial-" + (i + 1)), scenario, seconds));
  const chartGpu = scenario === "gpu" && raw.every(row => row.diagnostics.gpu.mean_busiest_engine_percent > 0);
  const trials = raw.map(({ values, diagnostics }, i) => ({
    trial: i + 1,
    samples: [{ side: "head", metrics: {
      ...values,
      ...(chartGpu ? {
        "windows.gpu.busiest.mean.percent": diagnostics.gpu.mean_busiest_engine_percent,
        "windows.gpu.busiest.peak.percent": diagnostics.gpu.peak_busiest_engine_percent,
      } : {}),
    } }],
  }));
  const result = {
    version: 1, scope: "source", repository: "Kooraseru-Hub/desktop-companion", head: revision,
    run: evidence.runId, attempt: "1",
    engine: "Windows local desktop " + evidence.architecture + " " + scenario,
    started: evidence.started, trials,
  };
  fs.writeFileSync(path.join(output, "result.json"), JSON.stringify(result, null, 2) + "\n");
  const summary = Object.fromEntries(Object.keys(trials[0].samples[0].metrics).map(key => {
    const values = trials.map(trial => trial.samples[0].metrics[key]).sort((a, b) => a - b);
    const middle = (values.length - 1) / 2;
    return [key, { min: values[0], median: (values[Math.floor(middle)] + values[Math.ceil(middle)]) / 2, max: values.at(-1) }];
  }));
  fs.writeFileSync(path.join(output, "statistics.json"), JSON.stringify({
    trialCount, metrics: summary, diagnostics: raw.map(row => row.diagnostics),
  }, null, 2) + "\n");
  if (trialCount > 1) {
    const series = raw.map(({ intervals }, i) => {
      const stride = Math.ceil(intervals.length / 2048);
      return { name: "Trial " + (i + 1), samples: intervals.filter((_, index) => index % stride === 0) };
    });
    fs.writeFileSync(path.join(output, "comparison-extra.json"), JSON.stringify({
      version: 2, kind: "ecdf", title: "Captured frame intervals", unit: "ms",
      baseline: series[0].name, focus: series.slice(0, 6).map(row => row.name), series,
    }, null, 2) + "\n");
  }
}

function run(packageRoot, output, revision, scenario = "idle", count = "5", duration = "30") {
  assert.equal(process.platform, "win32", "local Windows desktop required");
  assert.ok(["arm64", "x64"].includes(process.arch));
  assert.match(revision, /^[a-f0-9]{40}$/, "supply the exact packaged source commit");
  const trialCount = Number(count), seconds = Number(duration);
  bounds(scenario, trialCount, seconds);
  const environment = JSON.parse(invoke("pwsh", ["-NoProfile", "-Command",
    "$s=Get-CimInstance Win32_OperatingSystem; if ($s.ProductType -ne 1 -or [int]$s.BuildNumber -lt 22000 -or -not [Environment]::UserInteractive) { throw 'Windows 11 interactive desktop required' }; [ordered]@{windowsBuild=[int]$s.BuildNumber; processorArchitecture=[int](Get-CimInstance Win32_Processor | Select-Object -First 1).Architecture; gpus=@(Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion)} | ConvertTo-Json -Compress -Depth 4"], {}));
  assert.equal(environment.processorArchitecture, process.arch === "arm64" ? 12 : 9, "use a native Windows Node.js installation");
  const started = new Date().toISOString(), runId = String(Date.now());
  packageRoot = path.resolve(packageRoot);
  output = path.resolve(output);
  assert.ok(!fs.existsSync(output), "choose a fresh benchmark output directory");
  const executable = path.join(packageRoot, "bin/desktop-companion.exe");
  const identity = packageIdentity(packageRoot, process.arch, revision);
  fs.mkdirSync(output, { recursive: true });
  const metadata = {
    version: 1, kind: "local-desktop", runId, revision, scenario, seconds, started, trialCount,
    architecture: process.arch, ...environment, cpu: os.cpus()[0]?.model,
    logicalProcessors: os.availableParallelism(), ramBytes: os.totalmem(), frameLimit: 60, ...identity,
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
    } finally {
      for (const name of ["frame.png", "profile.json", "process.json", "stdout.log", "stderr.log"]) {
        const file = path.join(work, name);
        if (fs.existsSync(file)) fs.copyFileSync(file, path.join(destination, name));
      }
      fs.rmSync(work, { recursive: true, force: true });
    }
  }
  trial(0, true);
  readTrial(path.join(output, "warmup"), scenario, scenario === "soak" ? 30 : seconds);
  for (let i = 1; i <= trialCount; i++) {
    trial(i, false);
    readTrial(path.join(output, "trial-" + i), scenario, seconds);
  }
  fs.writeFileSync(path.join(output, "local-evidence.json"), JSON.stringify(metadata, null, 2) + "\n");
  ingest(output, packageRoot, revision);
}

if (require.main === module) {
  const args = process.argv.slice(2);
  if (args[0] === "--ingest") ingest(args[1], args[2], args[3]);
  else run(...args);
}
module.exports = { ingest, metrics, summarizeGpu, summarizeSoak };
