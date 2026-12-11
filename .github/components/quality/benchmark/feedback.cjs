"use strict";
const fs = require("node:fs");
const { imageAddress } = require("./preview-image.cjs");
const { validate, measurements } = require("./result.cjs");
const Badge = require(require("node:path").resolve(".github/components/quality/reporting/badges.cjs"));
const {badge,centered,table} = require("../reporting/summary-ui.cjs");
const SHA = /^[a-f0-9]{40}$/;
const ID = /^[1-9][0-9]{0,19}$/;
const REPO = /^[\w.-]+\/[\w.-]+$/;
const START = "<!-- scaffold-pr-benchmark:v1 ";
const END = "<!-- /scaffold-pr-benchmark -->";
const marker = /<!-- scaffold-pr-benchmark:v1 ([a-f0-9]{40}) ([a-f0-9]{40}) ([1-9][0-9]{0,19}) -->[\s\S]*?<!-- \/scaffold-pr-benchmark -->/;
const input = {base:"BENCHMARK_BASE",head:"BENCHMARK_HEAD",repository:"GITHUB_REPOSITORY",pr:"BENCHMARK_PR",run:"GITHUB_RUN_ID"};

function strip(body) { return (body || "").replace(marker, "").trimEnd(); }
function stored(body,head,base) {
    const match = marker.exec(body || "");
    return match && match[1] === head && match[2] === base ? match[3] : null;
}
function measurementRows(receipt) {
    const data = validate(receipt, { scope: "pr" });
    const fmt = n => Number.isFinite(n) ? n.toPrecision(4) + "×" : "—";
    return [
        "**" + {pass:"Passed",regression:"Regression detected",inconclusive:"Inconclusive"}[receipt.verdict.state] +
            "** · " + receipt.engine + " · " + receipt.trials.length + " paired trials",
        "",
        table(["Metric","Candidate / base","Base first","Candidate first"],measurements(data).map(row=>[
            ["left",row.metric],["right",fmt(row.ratio)],["right",fmt(row.baseFirst)],["right",fmt(row.headFirst)],
        ])),
        "",
    ];
}
function insert(body, fragment) {
    const clean = strip(body);
    const boundary = /^#{2,3} Validation$/m.exec(clean);
    if (!fragment) return clean;
    return boundary ? clean.slice(0,boundary.index).trimEnd()+"\n\n"+fragment+"\n\n"+clean.slice(boundary.index) :
        clean+"\n\n"+fragment;
}
function restore(body,prior,head,base) {
    const match=marker.exec(prior||"");
    return insert(body,match&&match[1]===head&&match[2]===base&&match[0].length<=16000?match[0]:"");
}
function section({head,base,run,repository,repositoryId,pr,attempt,receipt,theme,historical=false,artifact,image}) {
    if (!SHA.test(head || "") || !SHA.test(base || "") || !ID.test(run || "") || !REPO.test(repository || "")) return "";
    const url = "https://github.com/"+repository+"/actions/runs/"+run;
    const verdict = {
        pass:["passed","success.1","lu:Check"],
        regression:["regression detected","failure.1","lu:X"],
        inconclusive:["inconclusive","warning.1","lu:Clock"],
    }[receipt?.verdict?.state] ?? ["complete","workflow.1","lu:Clock"];
    const buttons = [badge(theme,"benchmark",...verdict,url),badge(theme,"actions","benchmark run","workflow.1","githubactions",url)];
    if(ID.test(String(artifact??"")))buttons.push(badge(theme,"artifacts","benchmark outputs","workflow.2","lu:Package",url+"#artifacts"));
    return [
        START+head+" "+base+" "+run+" -->",
        "### Benchmark Results",
        "",
        centered(buttons),
        "",
        ...(historical ? ["**Historical comparison:** the accepted base has changed since this run.",""] : []),
        ...(imageAddress(image,{head,run,repository,repositoryId,pr,attempt}) ?
            ['<p align="center"><img width="100%" src="'+image+'" alt="Measured base and candidate timings for each paired trial"></p>',""] : []),
        ...measurementRows(receipt),
        "Base `"+base.slice(0,12)+"`, candidate `"+head.slice(0,12)+"`.",
        ...(ID.test(String(artifact??""))?["",table(["Artifact","Contents"],[[
            ["center",badge(theme,"download","paired comparison","workflow.2","lu:Package",url+"/artifacts/"+artifact)],
            ["left","SVG chart, raw timings, and offline interactive report. Extract the archive and open report.html."],
        ]])]:[]),
        END,
    ].join("\n");
}
function decorate(body,context) { return insert(body,section(context)); }
function current(p,ref,context,branch) {
    return p?.state === "open" && p.draft === false && ref?.object?.sha === context.base && p.head?.sha === context.head
        && p.base?.ref === branch && p.base?.repo?.full_name === context.repository && p.head?.repo?.full_name === context.repository;
}
async function publish(context,branch,slug,receipt,api,owned,readToken,theme) {
    if (!receipt || receipt.version !== 1 || context.attempt && receipt.attempt !== context.attempt || !Object.keys(input).every(k => receipt[k] === context[k])
        || !ID.test(context.pr || "") || !/^[a-z0-9][a-z0-9-]*$/i.test(slug || "") || !SHA.test(context.base||"") || !SHA.test(context.head||"") || !ID.test(context.run||"") || !REPO.test(context.repository||""))
        throw Error("Unexpected paired benchmark receipt");
    const base = "/repos/"+context.repository;
    const isCurrent = async () => {
        const pull = await api("GET",base+"/pulls/"+context.pr,undefined,false,readToken);
        const ref = await api("GET",base+"/git/ref/heads/"+encodeURIComponent(branch),undefined,false,readToken);
        return current(pull,ref,context,branch);
    };
    if (!await isCurrent()) throw Error("Benchmark pair is no longer current");
    const comments = await api("GET",base+"/issues/"+context.pr+"/comments?per_page=100",undefined,true,readToken);
    const revision = "/"+context.repository+"/commit/"+context.head+")";
    const summary = comments.find(c => owned(c,slug) && c.body.includes(revision));
    if (!summary) {
        console.log("No current bot-owned PR summary; comparison remains available on the workflow run.");
        return;
    }
    if (!await isCurrent()) throw Error("Benchmark pair changed before feedback");
    const body = decorate(summary.body,{...context,receipt,theme:theme||await Badge.load(context.repository)});
    if (body !== summary.body) await api("PATCH",base+"/issues/comments/"+summary.id,{body});
}
module.exports = {stored,section,strip,decorate,current,publish,restore};
if (require.main === module) {
    const env = process.env;
    const context = Object.fromEntries(Object.entries(input).map(([k,v]) => [k,env[v]]));
    context.artifact=env.BENCHMARK_ARTIFACT;
    context.image=env.BENCHMARK_IMAGE;
    context.repositoryId=env.GITHUB_REPOSITORY_ID;
    context.attempt=env.GITHUB_RUN_ATTEMPT;
    const {api,owned} = require(require("node:path").resolve(".github/components/quality/code-review/summary.cjs"));
    Promise.resolve().then(() => publish(context,env.CI_DEFAULT_BRANCH,env.BENCHMARK_APP,
        JSON.parse(fs.readFileSync("build/pr-benchmark/result.json","utf8")),api,owned,env.GH_READ_TOKEN))
        .catch(e => { console.error(e.message); process.exitCode = 1; });
}
