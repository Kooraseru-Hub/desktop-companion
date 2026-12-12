"use strict";
const test=require("node:test"),assert=require("node:assert/strict");
const {validate,validateManagedSources}=require("./contracts.cjs");
const f=".github/workflows/publish.yml",sha="a".repeat(40),key="owner/action@"+sha;
const workflow={on:{workflow_dispatch:{}},jobs:{publish:{steps:[{uses:"owner/action/sub@"+sha}]}}};
const lock={workflows:{[f]:[key]},dependencies:{[key]:{commit:"sha1-"+sha}}};
test("publication-only lock entries are verified",()=>{
 assert.doesNotThrow(()=>validate({[f]:workflow},lock));
 assert.throws(()=>validate({[f]:workflow},{...lock,workflows:{} }),/not enrolled/);
 assert.throws(()=>validate({[f]:workflow},{...lock,dependencies:{} }),/invalid lock entry/);
});
test("local composite action dependencies must be locked by every caller",()=>{
 const caller={jobs:{publish:{steps:[{uses:"./action"}]}}};
 assert.doesNotThrow(()=>validate({[f]:caller},lock,()=>({runs:{steps:[{uses:key}]}})));
 assert.throws(()=>validate({[f]:caller},{...lock,workflows:{[f]:[]}},()=>({runs:{steps:[{uses:key}]}})),/missing or invalid/);
});
test("missing and cyclic dependencies fail preflight",()=>{
 assert.throws(()=>validate({[f]:{jobs:{a:{needs:"b"}}}},lock),/missing dependency/);
 assert.throws(()=>validate({[f]:{jobs:{a:{needs:"a"}}}},lock),/cyclic/);
});

test("managed runtime sources reject independently pinned first-party checkouts",()=>{
 const manifest={dependencies:{"tools.ciPackages":{provider:"git-source",options:{commit:sha}}}};
 const check=steps=>validateManagedSources({[f]:{jobs:{build:{steps}}}},manifest);
 assert.throws(()=>check([{with:{repository:"Kooraseru-Hub/CI-Packages",ref:sha}}]),/tools.ciPackages/);
 assert.throws(()=>check([{with:{repository:"Kooraseru-Hub/Template",ref:sha}}]),/unmanaged first-party/);
 assert.throws(()=>check([{run:"curl https://raw.githubusercontent.com/Kooraseru-Hub/.github/"+sha+"/config/benchmark-theme.json"}]),/tools.benchmarkTheme/);
 assert.throws(()=>check([{uses:"Kooraseru-Hub/CI-Packages/packages/releases/verify@"+"b".repeat(40)}]),/revision differs/);
 assert.doesNotThrow(()=>check([{with:{repository:"Kooraseru-Hub/Template",ref:"${{ inputs.component_ref }}"}},{uses:"Kooraseru-Hub/CI-Packages/packages/releases/verify@"+sha}]));
});
