"use strict";

const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { verifyMachine, verifyResources, verifyProvenance, packageBytes } = require("../../source/packaging/test-windows.cjs");

function temporary(t) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "desktop-package-test-"));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  return directory;
}

test("package executable must have the declared Windows machine type", t => {
  const file = path.join(temporary(t), "companion.exe");
  const binary = Buffer.alloc(70);
  binary.write("MZ");
  binary.writeUInt32LE(64, 60);
  binary.write("PE\0\0", 64);
  binary.writeUInt16LE(0x8664, 68);
  fs.writeFileSync(file, binary);
  verifyMachine(file, "x86_64");
  assert.throws(() => verifyMachine(file, "aarch64"), /Incorrect executable architecture/);
});

test("package resource validation catches a corrupt factory payload", t => {
  const directory = temporary(t);
  const resources = path.join(directory, "share/desktop-companion/resources");
  fs.mkdirSync(resources, { recursive: true });
  const payload = path.join(resources, "asset");
  fs.writeFileSync(payload, "factory");
  fs.writeFileSync(path.join(resources, "manifest.json"), JSON.stringify({
    defaults: { model: "asset", idle: "asset", walk: "asset" },
    files: { asset: { sha256: createHash("sha256").update("factory").digest("hex") } },
  }));
  verifyResources(directory);
  fs.writeFileSync(payload, "changed");
  assert.throws(() => verifyResources(directory), /asset/);
});

test("package byte inventory measures nested regular files without following links", t => {
  const root = temporary(t);
  fs.mkdirSync(path.join(root, "share"));
  fs.writeFileSync(path.join(root, "bin"), "123");
  fs.writeFileSync(path.join(root, "share", "asset"), "4567");
  assert.equal(packageBytes(root), 7);
});

test("desktop metrics reject fake or incomplete render samples", () => {
  const { metrics } = require("../../source/packaging/benchmark-windows.cjs");
  const profile = {
    startup_first_capture_ms: 100, startup_first_present_ms: 120, model_load_ms: 20, animation_load_ms: 4, capture_fps: 60,
    capture_interval_p95_ms: 17, capture_interval_p99_ms: 18,
    render_ms_per_update: 2, render_p95_ms: 3, render_p99_ms: 4,
    presentation_ms_per_upload: 1, captures: 100, presents: 99,
    capture_interval_samples: 99, render_samples: 100,
  };
  const process = { cpu_one_core_percent: 20, sampled_peak_working_set_bytes: 1024, sampled_peak_private_bytes: 512, samples: 10 };
  assert.equal(metrics(profile, process)["windows.capture.fps"], 60);
  assert.throws(() => metrics({ ...profile, captures: 1 }, process), /insufficient actual/);
  assert.throws(() => metrics({ ...profile, capture_fps: NaN }, process), /invalid desktop metrics/);
});

test("package provenance binds the release to its exact source revision and native target", t => {
  const directory = temporary(t);
  const share = path.join(directory, "share/desktop-companion");
  fs.mkdirSync(share, { recursive: true });
  const revision = "a".repeat(40);
  fs.writeFileSync(path.join(share, "build.json"), JSON.stringify({
    version: 1, revision, host: "windows-arm64", target: "windows-aarch64",
    toolchain: "1.98.0-aarch64-pc-windows-msvc", profile: "release",
  }));
  assert.equal(verifyProvenance(directory, "aarch64", revision).revision, revision);
  assert.throws(() => verifyProvenance(directory, "aarch64", "b".repeat(40)), /revision does not match/);
  assert.throws(() => verifyProvenance(directory, "x86_64", revision), /windows-arm64/);
});

test("GPU counter reports retain true zeroes and reject unavailable counters", () => {
  const { summarizeGpu } = require("../../source/packaging/benchmark-windows.cjs");
  const gpu_samples = [0, 10, 20].map(percent => ({ engines: [{ percent }, { percent: 0 }] }));
  assert.deepEqual(summarizeGpu({ gpu_requested: true, gpu_samples }), { samples: 3, mean_busiest_engine_percent: 10, peak_busiest_engine_percent: 20 });
  assert.throws(() => summarizeGpu({ gpu_requested: true, gpu_error: "unsupported", gpu_samples: [] }), /unavailable/);
});
test("soak reports compare robust early and late medians without claiming a leak", () => {
  const { summarizeSoak } = require("../../source/packaging/benchmark-windows.cjs");
  const series = Array.from({ length: 121 }, (_, i) => ({
    elapsed_ms: i * 1000, working_set_bytes: 1000 + i, private_bytes: 500 + i,
  }));
  const result = summarizeSoak({ series }, 120);
  assert.ok(result.private_bytes.change > 0);
  assert.equal(result.private_bytes.change, result.working_set_bytes.change);
  assert.throws(() => summarizeSoak({ series: [] }, 120), /insufficient/);
});

test("local ingest rebuilds reports from raw captures and rejects a mismatched package", t => {
  const { ingest } = require("../../source/packaging/benchmark-windows.cjs");
  const root = temporary(t);
  const output = path.join(root, "evidence");
  const packageRoot = path.join(root, "package");
  const executable = path.join(packageRoot, "bin/desktop-companion.exe");
  const share = path.join(packageRoot, "share/desktop-companion");
  const resource = path.join(share, "resources");
  fs.mkdirSync(path.dirname(executable), { recursive: true });
  fs.mkdirSync(resource, { recursive: true });
  const binary = Buffer.alloc(216);
  binary.write("MZ");
  binary.writeUInt32LE(64, 60);
  binary.write("PE\0\0", 64);
  binary.writeUInt16LE(0xaa64, 68);
  binary.writeUInt16LE(128, 84);
  binary.writeUInt16LE(0x20b, 88);
  fs.writeFileSync(executable, binary);
  function digest(content) {
    return createHash("sha256").update(content).digest("hex");
  }
  const revision = "a".repeat(40);
  const toolchain = "1.98.0-aarch64-pc-windows-msvc";
  const manifest = JSON.stringify({
    defaults: { model: "asset", idle: "asset", walk: "asset" }, files: { asset: { sha256: digest("factory") } },
  });
  fs.writeFileSync(path.join(resource, "asset"), "factory");
  fs.writeFileSync(path.join(resource, "manifest.json"), manifest);
  const provenance = JSON.stringify({
    version: 1, revision, host: "windows-arm64", target: "windows-aarch64", toolchain, profile: "release", vcRuntime: {},
  });
  fs.writeFileSync(path.join(share, "build.json"), provenance);
  for (const folder of ["warmup", "trial-1", "trial-2", "trial-3"]) {
    const directory = path.join(output, folder);
    fs.mkdirSync(directory, { recursive: true });
    fs.writeFileSync(path.join(directory, "frame.png"), Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]));
    fs.writeFileSync(path.join(directory, "profile.json"), JSON.stringify({
      startup_first_capture_ms: 100, startup_first_present_ms: 120, model_load_ms: 20, animation_load_ms: 4,
      capture_fps: 60, capture_interval_p95_ms: 17, capture_interval_p99_ms: 18, frame_limit: 60,
      render_ms_per_update: 2, render_p95_ms: 3, render_p99_ms: 4, presentation_ms_per_upload: 1,
      captures: 100, presents: 99, capture_interval_samples: 99, render_samples: 100,
      capture_intervals_ms: Array(99).fill(17), render_durations_ms: Array(100).fill(2),
    }));
    fs.writeFileSync(path.join(directory, "process.json"), JSON.stringify({
      elapsed_ms: 15000, cpu_one_core_percent: 20, sampled_peak_working_set_bytes: 1024,
      sampled_peak_private_bytes: 512, samples: 10,
    }));
  }
  const evidence = {
    version: 1, kind: "local-desktop", revision, runId: "1", started: "2026-12-12T12:00:00Z",
    windowsBuild: 22000, processorArchitecture: 12, frameLimit: 60, scenario: "idle", trialCount: 3, seconds: 15, architecture: "arm64",
    executableSha256: digest(binary), resourcesSha256: digest(manifest),
    provenanceSha256: digest(provenance), packageBytes: packageBytes(packageRoot), toolchain,
  };
  const evidencePath = path.join(output, "local-evidence.json");
  fs.writeFileSync(evidencePath, JSON.stringify(evidence));
  ingest(output, packageRoot, revision);
  const result = JSON.parse(fs.readFileSync(path.join(output, "result.json"), "utf8"));
  assert.equal(result.trials.length, 3);
  assert.equal(result.trials[0].samples[0].metrics["windows.startup.present.ms"], 120);
  assert.equal(result.engine, "Windows local desktop arm64 idle");
  assert.ok(fs.existsSync(path.join(output, "comparison-extra.json")));
  fs.writeFileSync(evidencePath, JSON.stringify({ ...evidence, executableSha256: "0".repeat(64) }));
  assert.throws(() => ingest(output, packageRoot, revision), /executableSha256/);
});

test("portable Windows packages include and verify the imported Visual C++ runtime", t => {
  const { imports, verify } = require("../../source/packaging/windows-runtime.cjs");
  const root = temporary(t);
  const bin = path.join(root, "bin");
  const share = path.join(root, "share/desktop-companion");
  fs.mkdirSync(bin, { recursive: true });
  fs.mkdirSync(share, { recursive: true });
  const pe = Buffer.alloc(1024);
  const optional = 88, table = optional + 240;
  pe.write("MZ");
  pe.writeUInt32LE(64, 60);
  pe.write("PE\0\0", 64);
  pe.writeUInt16LE(0x8664, 68);
  pe.writeUInt16LE(1, 70);
  pe.writeUInt16LE(240, 84);
  pe.writeUInt16LE(0x20b, optional);
  pe.writeUInt32LE(0x1000, optional + 120);
  pe.writeUInt32LE(40, optional + 124);
  pe.writeUInt32LE(0x1000, table + 12);
  pe.writeUInt32LE(512, table + 16);
  pe.writeUInt32LE(512, table + 20);
  pe.writeUInt32LE(0x1030, 512 + 12);
  pe.write("VCRUNTIME140.dll\0", 512 + 0x30);
  const exe = path.join(bin, "desktop-companion.exe");
  fs.writeFileSync(exe, pe);
  assert.deepEqual(imports(exe), ["vcruntime140.dll"]);

  const runtime = Buffer.from(pe);
  runtime.writeUInt32LE(0, optional + 120);
  const runtimePath = path.join(bin, "vcruntime140.dll");
  fs.writeFileSync(runtimePath, runtime);
  const vcRuntime = { "vcruntime140.dll": createHash("sha256").update(runtime).digest("hex") };
  fs.writeFileSync(path.join(share, "build.json"), JSON.stringify({ vcRuntime }));
  verify(root, "x86_64");

  runtime[900] = 1;
  fs.writeFileSync(runtimePath, runtime);
  assert.throws(() => verify(root, "x86_64"), /VC runtime hash mismatch/);
  fs.rmSync(runtimePath);
  assert.throws(() => verify(root, "x86_64"), /ENOENT/);
});
