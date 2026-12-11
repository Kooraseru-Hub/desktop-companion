"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const {decide} = require("./access.cjs");
const base = "a".repeat(40), head = "b".repeat(40);
const repo = "Kooraseru-Hub/Template";
const same = {full_name: repo};
const author = {id: 10, type: "User", login: "author"};
const reviewer = {id: 11, type: "User", login: "reviewer"};
const env = {repo, base, head, branch: "source", ref: "refs/heads/source", pr: "2", ci: "5",
    event: "workflow_run"};
const pr = {state: "open", number: 2, draft: false, user: author,
    base: {ref: "source", sha: base, repo: same}, head: {ref: "work", sha: head, repo: same}};
const run = {path: ".github/workflows/ci.yml", event: "pull_request", status: "completed", conclusion: "success",
    actor: author, head_sha: head, head_branch: "work", head_repository: same, pull_requests: [{number: 2}], run_attempt: 1};
const jobs = ["CI Required", "Code Warnings"].map(name => ({name, status: "completed", conclusion: "success"}));
const approval = {state: "COMMENTED", body: "/benchmark approve", commit_id: head, user: reviewer, id: 1, submitted_at: "now"};
const manual = {event: "workflow_dispatch", path: ".github/workflows/manual.yml", head_sha: base,
    head_branch: "source", head_repository: same, run_attempt: 1, actor: author};
const dispatch = {...env, event: "workflow_dispatch", runId: "9", attempt: "1"};

function read(options = {}) {
    return endpoint => {
        if (endpoint.includes("/collaborators/author/")) return {role_name: options.role ?? "triage",
            permission: "read", user: {...author, id: options.userId ?? author.id}};
        if (endpoint.includes("/collaborators/reviewer/")) return {role_name: options.reviewRole ?? "triage", user: reviewer};
        if (endpoint.endsWith("/pulls/2")) return options.pr ?? pr;
        if (endpoint.includes("/refs/") || endpoint.includes("/ref/")) return {object: {sha: options.base ?? base}};
        if (endpoint.endsWith("/runs/5")) return options.run ?? run;
        if (endpoint.endsWith("/runs/9")) return options.manual ?? manual;
        if (endpoint.includes("/jobs?")) return [{jobs: options.jobs ?? jobs}];
        if (endpoint.includes("/reviews?")) return [options.reviews ?? []];
        if (endpoint.includes("/compare/" + base + "..." + head + "?")) return {
            files: options.files ?? [{filename: "source/example.txt"}]};
        throw Error("Unexpected fixture endpoint: " + endpoint);
    };
}

test("Triage can authorize own automatic PR; Read and mismatched identity cannot", () => {
    assert.equal(decide(env, read()).allowed, true);
    assert.equal(decide(env, read({role: "read"})).allowed, false);
    assert.equal(decide(env, read({userId: 19})).allowed, false);
    assert.equal(decide(env, read({run: {...run, actor: reviewer}})).allowed, false);
});
test("review approval is bound to the head, not a team or a past revision", () => {
    assert.equal(decide(env, read({role: "read", reviews: [approval]})).allowed, true);
    assert.equal(decide(env, read({role: "read", reviews: [{...approval, commit_id: base}]})).allowed, false);
    assert.equal(decide(env, read({reviews: [approval, {...approval, id: 2, state: "CHANGES_REQUESTED"}]})).allowed, false);
});
test("manual and rerun authorization require Write; only the accepted source may authorize", () => {
    assert.equal(decide(dispatch, read()).allowed, false);
    assert.equal(decide(dispatch, read({role: "write"})).allowed, true);
    assert.equal(decide({...dispatch, ref: "refs/heads/work"}, read({role: "write"})).allowed, false);
    const rerun = {...manual, run_attempt: 2, triggering_actor: reviewer};
    assert.equal(decide({...dispatch, attempt: "2"}, read({role: "write", manual: rerun})).allowed, false);
    assert.equal(decide({...dispatch, attempt: "2"}, read({role: "write", reviewRole: "write", manual: rerun})).allowed, true);
});
test("CI, exact current refs and protected paths cannot be skipped", () => {
    assert.equal(decide(env, read({jobs: jobs.slice(0, 1)})).allowed, false);
    assert.equal(decide(env, read({base: head})).allowed, false);
    assert.equal(decide(env, read({run: {...run, head_sha: base}})).allowed, false);
    assert.equal(decide(env, read({pr: {...pr, head: {...pr.head, repo: {full_name: "other/Template"}}}})).allowed, false);
    for (const f of [".github/workflows/ci.yml", "config/workflows.json", "dependencies/example", "CODEOWNERS"]) {
        const files = [{filename: "source/example.txt", previous_filename: f, status: "renamed"}];
        assert.equal(decide(env, read({files})).allowed, false);
        assert.equal(decide(dispatch, read({files, role: "write"})).allowed, false);
    }
    assert.equal(decide(env, read({files: Array.from({length: 300}, (_, i) => ({filename: "source/" + i}))})).allowed, false);
});

test("benchmark admission uses the accepted ref when PR base metadata lags", () => {
    const cached = {...pr,base:{...pr.base,sha:"c".repeat(40)}};
    assert.equal(decide(env,read({pr:cached})).allowed,true);
    assert.equal(decide(env,read({pr:cached,base:head})).allowed,false);
    assert.equal(decide(dispatch,read({pr:cached,role:"write"})).allowed,true);
    assert.equal(decide(dispatch,read({pr:cached,role:"triage"})).allowed,false);
});
