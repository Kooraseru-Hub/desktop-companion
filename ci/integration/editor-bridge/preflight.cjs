"use strict";

const fs = require("node:fs/promises");
const path = require("node:path");
const { spawn } = require("node:child_process");
const crypto = require("node:crypto");

// This is the only process this adapter starts. Check selection and implementations
// remain owned by preflight; language extensions retain all parsing responsibilities.
function execute(root, arguments_ = ["run", "--static"], environment = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn("lune", ["run", "ci/main.luau", "preflight", ...arguments_], {
      cwd: root, shell: false, windowsHide: true, env: { ...process.env, ...environment }, stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "", stderr = "";
    child.stdout.setEncoding("utf8"); child.stderr.setEncoding("utf8");
    child.stdout.on("data", chunk => { stdout += chunk; });
    child.stderr.on("data", chunk => { stderr += chunk; });
    child.on("error", reject);
    child.on("close", () => {
      try { resolve(JSON.parse(stdout)); }
      catch { reject(new Error((stderr || stdout || "Preflight returned no report").slice(-8000))); }
    });
  });
}

function relevant(root, uri) {
  if (uri.scheme !== "file") return false;
  const relative = path.relative(root, uri.fsPath);
  return relative !== ".." && !relative.startsWith(".." + path.sep) && !path.isAbsolute(relative)
    && !relative.split(path.sep).some(part => [".git", "build", "target", "node_modules", ".venv", "Library", "Temp"].includes(part));
}

function read(report) {
  if (report?.origin !== "local-preflight" || report.scope !== "saved-files" || !Array.isArray(report.results)) {
    throw new Error("Invalid preflight report shape");
  }
  return report.results.flatMap(result => {
    if (typeof result.check_id !== "string" || !["passed", "failed", "error", "unavailable"].includes(result.status)
        || !Array.isArray(result.findings)) throw new Error("Invalid preflight check result");
    const findings = result.findings.map(finding => {
      if (typeof finding.message !== "string" || !["error", "warning", "information"].includes(finding.severity)) {
        throw new Error("Invalid preflight finding");
      }
      for (const key of ["line", "column"]) {
        if (finding[key] !== undefined && (!Number.isInteger(finding[key]) || finding[key] < 1)) throw new Error("Invalid preflight position");
      }
      if (finding.file !== undefined && typeof finding.file !== "string") throw new Error("Invalid preflight path");
      return { ...finding, check_id: result.check_id };
    });
    if (!findings.length && result.status !== "passed") findings.push({ severity: "error", check_id: result.check_id,
      message: `${result.check_id}: ${result.status} without diagnostic details` });
    return findings;
  });
}

function publish(vscode, collection, root, findings) {
  const files = new Map();
  for (const finding of findings) {
    const uri = vscode.Uri.file(path.resolve(root, finding.file || "ci/main.luau"));
    if (!relevant(root, uri)) continue;
    const row = (finding.line || 1) - 1, column = (finding.column || 1) - 1;
    const diagnostic = new vscode.Diagnostic(new vscode.Range(row, column, row, column + 1), finding.message,
      { error: 0, warning: 1, information: 2 }[finding.severity]);
    diagnostic.source = "preflight"; diagnostic.code = finding.check_id;
    if (!files.has(uri.fsPath)) files.set(uri.fsPath, [uri, []]);
    files.get(uri.fsPath)[1].push(diagnostic);
  }
  collection.clear();
  for (const [uri, diagnostics] of files.values()) collection.set(uri, diagnostics);
}

async function activate(context, { vscode, folders, output, paused, run = execute, discover = root => execute(root, ["list"]), delay = 700 }) {
  const states = [];
  for (const folder of folders) {
    const root = folder.uri.fsPath;
    if (!await fs.stat(path.join(root, "ci/main.luau")).catch(() => null)) continue;
    if (!vscode.workspace.getConfiguration("repositoryBridge", folder.uri).get("preflightOnSave", true)) continue;
    const dynamic = new Map();
    let disposed = false, discoveryTimer, discoveryRunning = false, discoveryDirty = false;
    function add(id, patterns, tools = []) {
      const collection = vscode.languages.createDiagnosticCollection("preflight/" + id);
      const state = { workspace: root, check: id, status: "waiting", stale: true, runs: 0, results: [] };
      function toolEnvironment() {
        const environment = {};
        for (const tool of tools) {
          const extension = vscode.extensions?.getExtension(tool.extension);
          if (extension?.extensionUri) environment[tool.environment] = path.join(extension.extensionUri.fsPath, tool.path);
        }
        return environment;
      }
      const channel = "editor-" + crypto.createHash("sha256").update(id).digest("hex").slice(0, 16);
      let stopped = false, running = false, revision = 0, timer;
      function schedule() { clearTimeout(timer); timer = setTimeout(check, delay); }
      function request() { revision++; state.stale = true; schedule(); }
      async function check() {
        if (disposed || stopped || running) return;
        if (paused(root)) { state.status = "waiting"; schedule(); return; }
        running = true; state.status = "running"; state.runs++;
        const selected = revision;
        output.appendLine(`[preflight] Checking ${id}: ${root}`);
        try {
          const report = await run(root, ["run", id, "--channel", channel], toolEnvironment());
          const findings = read(report);
          if (!disposed && !stopped && selected === revision) {
            publish(vscode, collection, root, findings);
            state.results = report.results.map(result => ({ check_id: result.check_id, status: result.status }));
            state.status = report.results.every(result => result.status === "passed") ? "passed" : "failed";
            state.stale = false; state.finishedAt = new Date().toISOString(); delete state.error;
          }
        } catch (error) {
          if (!disposed && !stopped && selected === revision) {
            if (error.message.includes("another preflight run owns")) { state.status = "waiting"; revision++; }
            else {
              publish(vscode, collection, root, [{ severity: "error", message: error.message, check_id: id }]);
              state.status = "error"; state.error = error.message; state.stale = false;
            }
          }
        } finally { running = false; if (!disposed && !stopped && selected !== revision) schedule(); }
      }
      const subscriptions = [collection];
      for (const pattern of patterns) {
        const watcher = vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(folder, pattern));
        subscriptions.push(watcher);
        for (const subscribe of [watcher.onDidCreate, watcher.onDidChange, watcher.onDidDelete]) {
          subscriptions.push(subscribe.call(watcher, uri => { if (relevant(root, uri)) request(); }));
        }
      }
      states.push(state);
      const lane = { state, dispose() {
        stopped = true; clearTimeout(timer);
        for (const subscription of subscriptions) subscription.dispose();
        const index = states.indexOf(state); if (index >= 0) states.splice(index, 1);
        // In-flight dispatchers finish normally and release their own report locks.
      } };
      context.subscriptions.push(lane); request(); return lane;
    }
    add("--static", ["**/*"]);
    const discoveryErrors = vscode.languages.createDiagnosticCollection("preflight/discovery");
    async function refresh() {
      discoveryDirty = true;
      if (discoveryRunning || disposed) return;
      discoveryRunning = true;
      do {
        discoveryDirty = false;
        try {
          const checks = await discover(root);
          if (!Array.isArray(checks)) throw new Error("Invalid preflight discovery shape");
          const next = new Map();
          for (const check of checks) {
            if (!check.diagnostics) continue;
            const metadata = check.diagnostics;
            if (typeof check.id !== "string" || !Array.isArray(metadata.watch) || !metadata.watch.length
                || metadata.watch.some(pattern => typeof pattern !== "string")
                || (metadata.tools !== undefined && !Array.isArray(metadata.tools))) throw new Error("Invalid automatic diagnostic registration");
            for (const tool of metadata.tools || []) {
              if (typeof tool.extension !== "string" || typeof tool.path !== "string"
                  || !/^[A-Z][A-Z0-9_]*$/.test(tool.environment)
                  || path.isAbsolute(tool.path) || tool.path.split(/[\\/]/).some(part => part === "..")) throw new Error("Invalid diagnostic tool registration");
            }
            if (next.has(check.id)) throw new Error("Duplicate diagnostic check");
            next.set(check.id, metadata);
          }
          if (!disposed) {
            for (const [id, value] of dynamic) {
              if (!next.has(id) || JSON.stringify(next.get(id)) !== value.shape) { value.lane.dispose(); dynamic.delete(id); }
            }
            for (const [id, metadata] of next) {
              if (!dynamic.has(id)) dynamic.set(id, { shape: JSON.stringify(metadata), lane: add(id, metadata.watch, metadata.tools) });
            }
            discoveryErrors.clear();
          }
        } catch (error) {
          if (!disposed) publish(vscode, discoveryErrors, root, [{ severity: "error", message: error.message, check_id: "preflight.discovery" }]);
        }
      } while (discoveryDirty && !disposed);
      discoveryRunning = false;
    }
    // Provider declarations are discovered again after saved input changes. The
    // bridge owns no language/extension inventory and does not activate extensions.
    const watcher = vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(folder, "**/*"));
    const events = [watcher.onDidCreate, watcher.onDidChange, watcher.onDidDelete].map(subscribe => subscribe.call(watcher, uri => {
      if (!relevant(root, uri)) return;
      clearTimeout(discoveryTimer); discoveryTimer = setTimeout(refresh, delay);
    }));
    context.subscriptions.push(discoveryErrors, watcher, ...events, { dispose() { disposed = true; clearTimeout(discoveryTimer); } });
    await refresh();
  }
  return () => states.map(state => ({ ...state }));
}

module.exports = { activate, relevant, read, publish, execute };
