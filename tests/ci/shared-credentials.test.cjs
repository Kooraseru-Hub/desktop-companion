"use strict";
const test=require("node:test"),assert=require("node:assert/strict"),fs=require("node:fs"),path=require("node:path");
const root=path.resolve(__dirname,"../..");
const workflow=name=>fs.readFileSync(path.join(root,".github/workflows",name+".yml"),"utf8");
test("the publication planner handles release-only, documentation-only and no-publication consumers",t=>{
 const os=require("node:os"), {spawnSync}=require("node:child_process");
 const directory=fs.mkdtempSync(path.join(os.tmpdir(),"ci-capabilities-"));
 t.after(()=>fs.rmSync(directory,{recursive:true,force:true}));
 fs.mkdirSync(path.join(directory,"config"));
 const destination=path.join(directory,"output");
 const run=(targets,flags,preview=false)=>{
  fs.writeFileSync(destination,"");
  fs.writeFileSync(path.join(directory,"config/targets.toml"),
   "[github.source_publication]\ntargets = "+JSON.stringify(targets)+"\n[github.previews]\nenabled = "+preview+
   "\n[ci.capabilities]\n"+Object.entries(flags).map(([key,value])=>key+" = "+value).join("\n"));
  return spawnSync("python3",[path.join(root,".github/components/distribution/source-targets.py")],
   {cwd:directory,env:{...process.env,GITHUB_OUTPUT:destination},encoding:"utf8"});
 };
 for(const [targets,flags] of [
  [["releases"],{documentation:false,branches:false,tests:false}],
  [["pages"],{releases:false,branches:false,tests:false}],
  [[],{releases:false,documentation:false,branches:false}],
 ]){
  const process=run(targets,flags);
  assert.equal(process.status,0,process.stderr);
  const output=fs.readFileSync(destination,"utf8");
  assert.ok(output.includes("targets="+JSON.stringify(targets)+"\n"));
  for(const [name,value] of Object.entries(flags))assert.ok(output.includes(name+"="+value+"\n"));
 }
 assert.match(run(["pages"],{documentation:false}).stderr,/requires ci\.capabilities\.documentation/);
 assert.match(run([],{documentation:false},true).stderr,/previews require ci\.capabilities\.documentation/);
});
test("all Cloudflare preview transports use the shared secret without changing the internal environment contract",()=>{
 for(const name of ["review","preview"]){
  const source=workflow(name);
  assert.match(source,/CLOUDFLARE_API_TOKEN: \$\{\{ secrets\.CLOUDFLARE_PAGES_API_TOKEN \}\}/);
  assert.match(source,/CLOUDFLARE_ACCOUNT_ID: \$\{\{ vars\.CLOUDFLARE_ACCOUNT_ID \}\}/);
  assert.doesNotMatch(source,/secrets\.CLOUDFLARE_API_TOKEN\b/);
 }
});
test("the PR build does not receive publication credentials and only trusted default-branch CI verifies the App",()=>{
 const review=workflow("review");
 const job=workflow("source").split("\n  shared-app:\n")[1].split("\n  destinations:\n")[0];
 assert.match(job,/needs: \[required, destinations\]/);
 assert.match(job,/needs\.destinations\.outputs\.previews == 'true'/);
 assert.match(job,/uses: actions\/create-github-app-token@[a-f0-9]{40}/);
 assert.match(job,/private-key: \$\{\{ secrets\.APP_PRIVATE_KEY \}\}/);
 assert.match(job,/permission-metadata: read/);
 assert.match(job,/gh api \/installation\/repositories/);
 assert.match(job,/verifyProjectHost/);
 assert.match(job,/CLOUDFLARE_API_TOKEN: \$\{\{ secrets\.CLOUDFLARE_PAGES_API_TOKEN \}\}/);
 assert.match(job,/client-id: \$\{\{ vars\.APP_CLIENT_ID \|\| vars\.APP_ID \}\}/);
 assert.doesNotMatch(workflow("ci"),/secrets\.(APP_PRIVATE_KEY|CLOUDFLARE_PAGES_API_TOKEN)/);
 assert.match(review,/GH_TOKEN: \$\{\{ github\.token \}\}/);
});
test("manual and automatic preview builds use the same shared documentation renderer",()=>{
 for(const name of ["build","preview"])assert.match(workflow(name),/node \.github\/components\/documentation\/pages\/build\/run\.cjs/);
});

test("trusted inline reviews use scoped App authentication and the authenticated bot slug",()=>{
 const source=workflow("review").split("\n  feedback:\n")[1].split("\n  report:\n")[0];
 assert.match(source,/uses: actions\/create-github-app-token@[a-f0-9]{40}/);
 assert.match(source,/actions: read/);
 assert.doesNotMatch(source,/permission-actions: read|permission-contents: read/);
 assert.match(source,/permission-pull-requests: write/);
 assert.match(source,/GH_TOKEN: \$\{\{ steps\.app\.outputs\.token \}\}/);
 assert.doesNotMatch(source,/GH_TOKEN: \$\{\{ steps\.app\.outputs\.token \|\| github\.token \}\}/);
 assert.match(source,/GH_READ_TOKEN: \$\{\{ github\.token \}\}/);
 assert.match(source,/REVIEW_APP_SLUG: \$\{\{ steps\.installation\.outputs\.slug \}\}/);
 assert.doesNotMatch(source,/skip-token-revoke: true/);
 assert.doesNotMatch(source,/^\s+(owner|repositories):/m);
 assert.doesNotMatch(workflow("ci"),/create-github-app-token/);
});

test("the workflow entry points match the four lifecycles",()=>{
 const files=fs.readdirSync(path.join(root,".github/workflows")).filter(x=>x.endsWith(".yml"));
 const entrypoints=files.filter(x=>/^  (push|pull_request|pull_request_target|workflow_run|release|workflow_dispatch):/m.test(workflow(x.slice(0,-4))));
 assert.deepEqual(entrypoints,["ci.yml","manual.yml","review.yml","source.yml"]);
 for(const name of ["validate","build","github","maintenance","preview","publish"]){
  assert.match(workflow(name),/^  workflow_call:/m);
 }
 for(const name of ["validate","build"])assert.doesNotMatch(workflow(name),/secrets\.(APP_PRIVATE_KEY|CLOUDFLARE_PAGES_API_TOKEN)/);
 const ci=workflow("ci"),review=workflow("review"),manual=workflow("manual"),source=workflow("source");
 assert.match(ci,/types: \[.*closed\]/);
 assert.match(ci,/name: CI Required/);
 assert.match(ci,/name: Code Warnings/);
 assert.doesNotMatch(ci,/pull_request_target:|secrets\./);
 assert.match(review,/workflows: \[CI, PR-Update, Pull Request\]/);
 assert.match(review,/resolve\.cjs closed/);
 assert.match(review,/REQUEST_SHA: \$\{\{ needs\.resolve-closure\.outputs\.sha \}\}/);
 assert.match(review,/ref: \$\{\{ github\.sha \}\}/);
 assert.doesNotMatch(review,/ref: \$\{\{ github\.event\.pull_request\.head/);
 assert.match(manual,/^  workflow_dispatch:/m);
 for(const name of ["maintenance","preview","publish","review"])assert.ok(manual.includes("uses: ./.github/workflows/"+name+".yml"));
 assert.match(source,/^  push:\n    branches: \[source\]/m);
 assert.match(source,/needs: \[required, shared-app, destinations\]/);
 assert.match(source,/target: source[\s\S]*revision: \$\{\{ github\.sha \}\}/);
 assert.match(source,/CODE_WARNINGS.*needs\.validate\.outputs\.code_warnings/);
 assert.match(workflow("github"),/SOURCE_TARGETS/);
});

test("previews consume the shared organization project without a repository-specific hostname",()=>{
 const config=fs.readFileSync(path.join(root,".github/config/targets.toml"),"utf8");
 assert.match(config,/^shared = true$/m);
 assert.match(config,/^enabled = (?:true|false)$/m);
 assert.doesNotMatch(config,/^cloudflare_(project|domain)\s*=/m);
 for(const name of ["build","review","preview","source"]){
  assert.match(workflow(name),/CLOUDFLARE_PAGES_PROJECT: \$\{\{ vars\.CLOUDFLARE_PAGES_PROJECT \}\}/);
 }
 assert.doesNotMatch(workflow("build"),/secrets\.CLOUDFLARE_PAGES_API_TOKEN/);
});

test("source and publish call reusable stages directly without nesting CI",()=>{
 for(const file of ["source","publish"]){
  assert.match(workflow(file),/uses: \.\/\.github\/workflows\/validate\.yml/);
  assert.match(workflow(file),/uses: \.\/\.github\/workflows\/build\.yml/);
  assert.doesNotMatch(workflow(file),/uses: \.\/\.github\/workflows\/ci\.yml/);
 }
});

require("../../.github/components/quality/code-review/app-installation.test.cjs");

test("persistent storage is an explicit accepted-branch operation, not a prerequisite for ordinary CI",()=>{
 const publish=workflow("publish"),storage=publish.split("\n  storage:\n")[1].split("\n  report:\n")[0];
 assert.match(storage,/inputs\.target == 'storage'/);
 assert.match(storage,/github\.ref_name == github\.event\.repository\.default_branch/);
 assert.match(storage,/needs: authorize/);
 assert.match(storage,/RCLONE_OAUTH: \$\{\{ secrets\.RCLONE_OAUTH \}\}/);
 assert.match(storage,/name: persistent-storage-receipt/);
 assert.doesNotMatch(storage,/rclone (?:sync|purge|delete)|GITHUB_STEP_SUMMARY/);
 for(const name of ["ci","validate","review","preview"])assert.doesNotMatch(workflow(name),/RCLONE_OAUTH|RCLONE_CLIENT_SECRET/);
 const build=workflow("build");
 const compileJob=build.split("\n  build:\n")[1].split("\n  save-persistent-cache:\n")[0];
 assert.doesNotMatch(compileJob,/RCLONE_(OAUTH|CLIENT_SECRET|CLIENT_ID)/);
 assert.match(workflow("source"),/persistent_cache: true[\s\S]*RCLONE_OAUTH: \$\{\{ secrets\.RCLONE_OAUTH \}\}[\s\S]*RCLONE_CLIENT_SECRET: \$\{\{ secrets\.RCLONE_CLIENT_SECRET \}\}/);
});


test("external publication has explicit confirmation and protected credential jobs",()=>{
 const publish=workflow("publish");
 const rehearsal=publish.split("\n  external-rehearsal:\n")[1].split("\n  roblox:\n")[0];
 const roblox=publish.split("\n  roblox:\n")[1].split("\n  devforum:\n")[0];
 const devforum=publish.split("\n  devforum:\n")[1].split("\n  report:\n")[0];
 assert.doesNotMatch(rehearsal,/secrets\./);
 for(const job of [roblox,devforum]){
  assert.match(job,/inputs\.confirm_external/);
  assert.match(job,/github\.ref_name == github\.event\.repository\.default_branch/);
  assert.match(job,/needs: \[required, authorize, external-rehearsal\]/);
 }
 assert.match(roblox,/environment: roblox-publish/);
 assert.match(devforum,/environment: ci-devforum/);
 for(const name of ["ci","build","validate","review","source","preview"])assert.doesNotMatch(workflow(name),/secrets\.(ROBLOX_API_KEY|DEVFORUM_USER_API_KEY)/);
});


test("trusted summary and preview writers use the same scoped App identity",()=>{
 for(const [name,slug] of [["review","SUMMARY_APP_SLUG"],["review","PREVIEW_APP_SLUG"],["preview","PREVIEW_APP_SLUG"]]){
  const source=workflow(name);
  assert.match(source,/uses: actions\/create-github-app-token@[a-f0-9]{40}/);
  assert.match(source,/permission-pull-requests: write/);
  assert.ok(source.includes(slug+": ${{ steps.app.outputs.app-slug }}"));
  assert.ok(source.includes("GH_LEGACY_TOKEN: ${{ github.token }}"));
  assert.ok(source.includes("GH_TOKEN: ${{ steps.app.outputs.token }}"));
 }
 assert.match(workflow("review"),/GH_READ_TOKEN: \$\{\{ github\.token \}\}/);
 assert.doesNotMatch(workflow("ci"),/create-github-app-token/);
});
