"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const Preflight = require("./preflight.cjs");

async function until(predicate) {
  for (let attempt = 0; attempt < 400; attempt++) {
    if (predicate()) return;
    await new Promise(resolve => setTimeout(resolve, 5));
  }
  throw new Error("Preflight scheduler did not reach expected state");
}

function report(findings = []) {
  return { origin: "local-preflight", scope: "saved-files", results: [{
    check_id: "example.contract", status: findings.length ? "failed" : "passed", findings,
  }] };
}

async function run() {
  const root = await fs.mkdtemp(path.join(os.tmpdir(), "companion-preflight-"));
  const context = { subscriptions: [] }, files = new Map(), events = {};
  let calls = 0, paused = false, releaseFirst, releaseSecond, releaseFinal;
  const first = new Promise(resolve => { releaseFirst = resolve; });
  const second = new Promise(resolve => { releaseSecond = resolve; });
  const final = new Promise(resolve => { releaseFinal = resolve; });
  const vscode = {
    Uri: { file: fsPath => ({ scheme: "file", fsPath }) },
    RelativePattern: class {},
    Range: class { constructor(...values) { this.values = values; } },
    Diagnostic: class { constructor(range, message, severity) { Object.assign(this, { range, message, severity }); } },
    workspace: {
      getConfiguration: () => ({ get: (_key, fallback) => fallback }),
      createFileSystemWatcher: () => Object.fromEntries([
        ...["onDidCreate", "onDidChange", "onDidDelete"].map(name => [name, callback => {
          if (!events[name]) events[name] = callback; return { dispose() {} };
        }]), ["dispose", () => {}],
      ]),
    },
    languages: { createDiagnosticCollection: () => ({ clear() { files.clear(); },
      set(uri, values) { files.set(uri.fsPath, values); }, dispose() { files.clear(); } }) },
  };
  const warning = { severity: "warning", file: "unopened.toml", line: 7, column: 2, message: "Broken cross-file contract" };
  try {
    await fs.mkdir(path.join(root, "ci"));
    await fs.writeFile(path.join(root, "ci/main.luau"), "return {}\n");
    const status = await Preflight.activate(context, { vscode, folders: [{ uri: vscode.Uri.file(root) }],
      output: { appendLine() {} }, paused: () => paused, delay: 5, discover: async () => [],
      run: async () => {
        calls++;
        if (calls === 1) return first;
        if (calls === 2) return second;
        if (calls === 5) return { origin: "wrong" };
        if (calls === 6) return final;
        return report();
      } });
    await until(() => calls === 1); // Startup runs without opening any document.
    for (let i = 0; i < 8; i++) events.onDidChange(vscode.Uri.file(path.join(root, "contract.toml")));
    assert.equal(status()[0].stale, true);
    releaseFirst(report([warning]));
    await until(() => calls === 2);
    assert.equal(files.size, 0, "an obsolete run published diagnostics");
    releaseSecond(report([warning]));
    await until(() => status()[0].status === "failed");
    const item = files.get(path.join(root, "unopened.toml"))[0];
    assert.equal(item.source, "preflight");
    assert.equal(item.severity, 1);
    assert.deepEqual(item.range.values, [6, 1, 6, 2]);
    events.onDidDelete(vscode.Uri.file(path.join(root, "contract.toml")));
    await until(() => status()[0].status === "passed");
    assert.equal(files.size, 0, "resolved contract finding remained in Problems");
    assert.equal(calls, 3, "bursts were not coalesced");

    paused = true;
    events.onDidCreate(vscode.Uri.file(path.join(root, "other.toml")));
    await until(() => status()[0].status === "waiting");
    assert.equal(calls, 3, "preflight overlapped a workflow");
    paused = false;
    await until(() => calls === 4 && status()[0].status === "passed");
    assert(!Preflight.relevant(root, vscode.Uri.file(path.join(root, "build/generated.toml"))));
    assert(!Preflight.relevant(root, vscode.Uri.file(path.join(root, "../outside.toml"))));
    events.onDidChange(vscode.Uri.file(path.join(root, "other.toml")));
    await until(() => status()[0].status === "error");
    assert.equal(files.size, 1, "invalid output silently passed");

    events.onDidChange(vscode.Uri.file(path.join(root, "other.toml")));
    await until(() => calls === 6);
    for (const item of context.subscriptions) item.dispose();
    releaseFinal(report([warning]));
    await new Promise(resolve => setTimeout(resolve, 20));
    assert.equal(files.size, 0, "disposed adapter published late diagnostics");
    assert.throws(() => Preflight.read(report([{ ...warning, line: 0 }])), /position/);
    assert.equal(Preflight.read({ ...report(), results: [{ check_id: "missing.tool", status: "unavailable", findings: [] }] })[0].severity, "error");

    const dynamicContext = { subscriptions: [] }, collections = new Map();
    let releaseCompiler;
    const compiler = new Promise(resolve => { releaseCompiler = resolve; });
    const dynamicVscode = { ...vscode,
      extensions: { getExtension: id => {
        assert.equal(id, "Example.future"); return { extensionUri: { fsPath: path.join(root, "tools") } };
      } },
      languages: { createDiagnosticCollection: name => {
        const owned = new Map(); collections.set(name, owned);
        return {clear(){owned.clear()},set(uri,items){owned.set(uri.fsPath,items)},dispose(){owned.clear()}};
      } },
    };
    const automatic = await Preflight.activate(dynamicContext, { vscode: dynamicVscode,
      folders: [{uri:vscode.Uri.file(root)}], output:{appendLine(){}}, paused:()=>false, delay:5,
      discover:async()=>[{id:"future.compiler",diagnostics:{watch:["**/*.future"],tools:[{
        extension:"Example.future",path:"bin/tool",environment:"EXAMPLE_TOOL",
      }]}}],
      run:async(_root,args,environment)=>{
        assert.match(args[3], /^editor-[a-f0-9]{16}$/);
        if(args[1]==="future.compiler") {
          assert.equal(environment.EXAMPLE_TOOL,path.join(root,"tools/bin/tool"));return compiler;
        }
        return report([warning]);
      },
    });
    await until(()=>automatic().find(item=>item.check==="--static")?.status==="failed");
    assert.equal(automatic().find(item=>item.check==="future.compiler").status,"running");
    assert.equal(collections.get("preflight/--static").size,1,"slow compiler blocked static findings");
    releaseCompiler(report());
    await until(()=>automatic().find(item=>item.check==="future.compiler").status==="passed");
    assert.equal(collections.get("preflight/--static").size,1,"compiler cleared another check's findings");
    for(const item of dynamicContext.subscriptions)item.dispose();

  } finally {
    for (const item of context.subscriptions) item.dispose();
    releaseFirst(report()); releaseSecond(report()); releaseFinal(report());
    assert.equal(path.dirname(path.resolve(root)), path.resolve(os.tmpdir()));
    assert(path.basename(root).startsWith("companion-preflight-"));
    await fs.rm(root, { recursive: true, force: true });
  }
}

module.exports = { run };
