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
    startup_first_capture_ms: 100, model_load_ms: 20, capture_fps: 60,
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
