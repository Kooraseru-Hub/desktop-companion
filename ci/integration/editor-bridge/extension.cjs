"use strict";

const vscode = require("vscode");
const fs = require("node:fs/promises");
const path = require("node:path");
const crypto = require("node:crypto");
const Preflight = require("./preflight.cjs");

// This adapter runs only in VS Code's existing extension host.
// Only approved static preflight may spawn a process; workflows remain extension-owned.
async function activate(context) {
  if (!vscode.workspace.isTrusted) return;
  const folders = (vscode.workspace.workspaceFolders || []).filter(f => f.uri.scheme === "file");
  const output = vscode.window.createOutputChannel("Local Actions Command Bridge");
  context.subscriptions.push(output);
  const completed = new Map();
  const active = new Map();
  const states = [];
  let disposed = false;
  function diagnostics(folder) {
    const root = folder.uri.fsPath;
    return vscode.languages.getDiagnostics().flatMap(([uri, items]) => {
      if (uri.scheme !== "file") return [];
      const relative = path.relative(root, uri.fsPath);
      if (relative === ".." || relative.startsWith(".." + path.sep) || path.isAbsolute(relative)) return [];
      return items.map(item => ({
        file: relative.split(path.sep).join("/"),
        severity: ["error", "warning", "information", "hint"][item.severity],
        message: item.message,
        source: item.source || null,
        code: typeof item.code === "object" ? item.code.value : item.code ?? null,
        line: item.range.start.line + 1,
        column: item.range.start.character + 1,
        endLine: item.range.end.line + 1,
        endColumn: item.range.end.character + 1,
        related: (item.relatedInformation || []).map(info => ({
          file: info.location.uri.fsPath,
          line: info.location.range.start.line + 1,
          column: info.location.range.start.character + 1,
          message: info.message,
        })),
      }));
    });
  }
  function owned(task) { return task.definition.type === "GitHub Local Actions"; }
  function record(execution, running) {
    if (!owned(execution.task)) return;
    const task = execution.task;
    const scope = task.scope;
    const item = {
      name: task.name,
      workspace: scope && scope.uri ? scope.uri.fsPath : null,
      log: task.definition.logPath || null,
      running,
    };
    if (running) {
      active.set(execution, item);
      for (const state of states) if (state.folder.uri.fsPath === item.workspace) state.startingUntil = 0;
    }
    else {
      active.delete(execution);
      completed.set(item.log || item.name, item);
      if (completed.size > 64) completed.delete(completed.keys().next().value);
    }
  }
  for (const execution of vscode.tasks.taskExecutions) record(execution, true);
  context.subscriptions.push(vscode.tasks.onDidStartTask(e => record(e.execution, true)));
  context.subscriptions.push(vscode.tasks.onDidEndTask(e => record(e.execution, false)));

  for (const folder of folders) {
    if (!await fs.stat(path.join(folder.uri.fsPath, ".github/workflows")).catch(() => null)) continue;
    const root = path.join(folder.uri.fsPath, "build/temp/runtime/local-actions");
    await fs.mkdir(root, { recursive: true });
    const state = { folder, root, token: crypto.randomBytes(32).toString("hex"), seen: new Set(), busy: false, startingUntil: 0 };
    states.push(state);
    await fs.writeFile(path.join(root, "session.json"), JSON.stringify({
      token: state.token, workspace: folder.uri.fsPath, workspaceFile: vscode.workspace.workspaceFile?.fsPath, pid: process.pid,
      operations: ["status", "start", "diagnostics"],
    }), { mode: 0o600 });
  }

  const preflight = await Preflight.activate(context, {
    vscode, folders: states.map(state => state.folder), output,
    paused: root => [...active.values()].some(task => task.workspace === root),
  });

  async function poll(state) {
    if (state.busy || disposed) return;
    state.busy = true;
    try {
      let session;
      try {
        session = JSON.parse(await fs.readFile(path.join(state.root, "session.json"), "utf8"));
      } catch (error) {
        if (error.code !== "ENOENT") throw error;
        // Disposable build output can be cleaned while this extension stays active.
        // Recreate our own session instead of leaving command access permanently dead.
        await fs.mkdir(state.root, { recursive: true });
        session = { token: state.token, workspace: state.folder.uri.fsPath, workspaceFile: vscode.workspace.workspaceFile?.fsPath, pid: process.pid,
          operations: ["status", "start", "diagnostics"] };
        await fs.writeFile(path.join(state.root, "session.json"), JSON.stringify(session), { mode: 0o600 });
      }
      if (session.token !== state.token) return;
      for (const name of await fs.readdir(state.root)) {
        if (!/^[a-f0-9]{32}\.request\.json$/.test(name) || state.seen.has(name)) continue;
        state.seen.add(name);
        const response = path.join(state.root, name.replace(".request.", ".response."));
        let result;
        try {
          const bytes = await fs.readFile(path.join(state.root, name));
          if (bytes.length > 1024 * 1024) throw new Error("Request exceeds limit");
          const request = JSON.parse(bytes);
          if (request.token !== state.token) throw new Error("Stale or unauthorized bridge session");
          if (Object.keys(request).some(k => !["token", "operation", "workflow", "source", "definition"].includes(k))) throw new Error("Unknown request field");
          if (!["status", "start", "diagnostics"].includes(request.operation)) throw new Error("Unsupported operation");
          const before = [...active.values()].filter(t => t.workspace === state.folder.uri.fsPath);
          if (request.operation === "start") {
            if (before.length || Date.now() < state.startingUntil) throw new Error("A GitHub Local Actions run is already active in this workspace");
            const file = request.workflow;
            if (typeof file !== "string" || !/^[a-zA-Z0-9_-]+\.ya?ml$/.test(file)) throw new Error("Expected a workflow filename");
            const uri = vscode.Uri.file(path.join(state.folder.uri.fsPath, ".github/workflows", file));
            const source = await fs.readFile(uri.fsPath, "utf8");
            if (request.source !== source) throw new Error("Workflow changed before execution; retry with its current contents");
            const definition = request.definition;
            if (!definition || typeof definition !== "object" || !definition.jobs) throw new Error("Expected a parsed workflow document");
            const name = definition.name || path.parse(file).name;
            if (typeof name !== "string" || /[\r\n]/.test(name)) throw new Error("Invalid workflow name");
            const extension = vscode.extensions.getExtension("SanjulaGanepola.github-local-actions");
            if (!extension) throw new Error("GitHub Local Actions is not installed");
            await extension.activate();
            state.startingUntil = Date.now() + 15000;
            try {
              await vscode.commands.executeCommand("githubLocalActions.runWorkflow", { workspaceFolder: state.folder, workflow: { uri, name, fileContent: source, yaml: definition } });
            } catch (error) { state.startingUntil = 0; throw error; }
          }
          result = { ok: true, logsDirectory: path.join(path.dirname(context.globalStorageUri.fsPath), "sanjulaganepola.github-local-actions"), starting: Date.now() < state.startingUntil, tasks: [...active.values(), ...completed.values()]
            .filter(t => t.workspace === state.folder.uri.fsPath) };
          if (request.operation === "diagnostics") {
            result.diagnostics = diagnostics(state.folder);
            result.preflight = preflight().filter(item => item.workspace === state.folder.uri.fsPath);
          }
        } catch (error) { result = { ok: false, error: String(error.message || error) }; }
        await fs.writeFile(response + ".tmp", JSON.stringify(result));
        await fs.rename(response + ".tmp", response);
      }
    } finally { state.busy = false; }
  }
  const timer = setInterval(() => {
    for (const state of states) poll(state).catch(error => output.appendLine(String(error)));
  }, 500);
  context.subscriptions.push({ dispose() {
    disposed = true;
    clearInterval(timer);
    for (const state of states) {
      const file = path.join(state.root, "session.json");
      fs.readFile(file, "utf8").then(bytes => {
        if (JSON.parse(bytes).token === state.token) return fs.unlink(file);
      }).catch(() => {});
    }
  }});
}

module.exports = { activate };
