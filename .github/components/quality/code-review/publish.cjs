"use strict";

const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const Live = require("./live-findings.cjs");
const { retryRead } = require("../workflows/retry-read.cjs");

const reportNames = ["rules-audit-findings", "code-review-findings"];

function commentsFor(findings, files) { return Live.split(findings,files).inline; }

function gh(args, input, token) {
  return execFileSync("gh", args, { input, encoding: "utf8", timeout: 45000, maxBuffer: 24 * 1024 * 1024, env: token ? {...process.env, GH_TOKEN:token} : process.env });
}

function api(endpoint, paginated = false, token) {
  const data = JSON.parse(retryRead(()=>gh(["api", "--method", "GET", endpoint, ...(paginated ? ["--paginate", "--slurp"] : [])],undefined,token)));
  return paginated ? data.flat() : data;
}

// Only reconcile threads created by our own review publisher. Never resolve
// a human discussion, even when the original bot finding has disappeared.
function owned(thread, appSlug = "") {
  const first = thread.comments?.nodes?.[0];
  // GraphQL's Bot actor exposes the App slug without the REST [bot] suffix.
  // Require the actor's Bot type before normalizing the login so a human
  // account with the same slug cannot be mistaken for our review publisher.
  if (first?.author?.__typename !== "Bot" || typeof first.author.login !== "string") return false;
  const login = first.author.login.toLowerCase().replace(/\[bot\]$/, "");
  const legacy = login === "github-actions";
  const app = /^[a-z0-9][a-z0-9-]*$/i.test(appSlug) && login === appSlug.toLowerCase();
  return (legacy || app) &&
    /^<!-- template-review:[a-f0-9]{64} -->\n/.test(first.body || "");
}

function signature(file, line, body) {
  return JSON.stringify([file, line, body.replace(/^<!-- template-review:[a-f0-9]{64} -->\n/, "")]);
}

function reconcile(desired, threads, complete, files, appSlug = "", sha = null) {
  const remaining = new Map(desired);
  const wanted = new Map([...desired].map(([key, item]) => [signature(item.path, item.line ?? null, item.body), key]));
  const covered = new Set();
  const remove = [];


  // Prefer existing human discussions, then unresolved bot-only threads.
  const ordered = [...threads].sort((a, b) =>
    Number(b.comments.totalCount > 1) - Number(a.comments.totalCount > 1) ||
    Number(a.isResolved) - Number(b.isResolved));
  for (const thread of ordered) {
    if (!owned(thread, appSlug)) continue;
    const root = thread.comments.nodes[0];
    // A new commit invalidates bot-only diagnostics, even if their text and line match.
    // Same-revision reruns remain idempotent; human replies are never deleted.
    if (sha && root.originalCommit?.oid !== sha) {
      if (complete && thread.comments.totalCount === 1) remove.push(thread.id);
      continue;
    }
    const fileLevel = thread.subjectType === "FILE";
    const key = !thread.isOutdated && (fileLevel || (Number.isInteger(thread.line) && thread.diffSide === "RIGHT"))
      ? wanted.get(signature(thread.path, fileLevel ? null : thread.line, root.body)) : undefined;
    if (key && !covered.has(key) && !thread.isResolved) {
      covered.add(key);
      remaining.delete(key);
      continue;
    }
    if (complete && thread.comments.totalCount === 1) remove.push(thread.id);
  }
  return { comments: [...remaining.values()], remove };
}

function graphql(query, variables) {
  const operation=()=>gh(["api", "graphql", "--input", "-"], JSON.stringify({ query, variables }));
  const result=JSON.parse(/^query\b/.test(query.trim())?retryRead(operation):operation());
  if (result.errors?.length || !result.data) throw new Error("Review thread GraphQL request failed");
  return result.data;
}

function reviewThreads(repository, pr) {
  const [owner, name] = repository.split("/");
  const query = `query($owner:String!, $name:String!, $number:Int!, $cursor:String) {
    repository(owner:$owner,name:$name) { pullRequest(number:$number) {
      reviewThreads(first:100,after:$cursor) {
        pageInfo { hasNextPage endCursor }
        nodes { id isResolved isOutdated path line diffSide subjectType
          comments(first:1) { totalCount nodes { databaseId body originalCommit { oid } author { __typename login } } } }
      }
    } }
  }`;
  const threads = [];
  let cursor = null;
  for (let page = 0; page < 100; page++) {
    const result = graphql(query, { owner, name, number: Number(pr), cursor }).repository?.pullRequest?.reviewThreads;
    if (!result || !Array.isArray(result.nodes)) throw new Error("Missing review threads");
    threads.push(...result.nodes);
    if (!result.pageInfo.hasNextPage) return threads;
    cursor = result.pageInfo.endCursor;
    if (!cursor) throw new Error("Missing review thread cursor");
  }
  throw new Error("Review thread pagination exceeded limit");
}

function deleteComment(endpoint,id,token,request=gh){
  if(!Number.isSafeInteger(id)||id<1)throw Error("Invalid review comment identity");
  // DELETE is sent once. A lost response is reconciled against fresh inventory on the next run.
  request(["api","--method","DELETE",endpoint+"/"+id],undefined,token);
}
function syncPages(repository,pr,desired,slug,isCurrent,env){
  const endpoint="repos/"+repository+"/issues/"+pr+"/comments";
  const comments=api(endpoint+"?per_page=100",true);
  const plan=Live.pagePlan(desired,comments,slug);
  for(const item of plan.write){
    if(!isCurrent())return;
    gh(["api","--method",item.id?"PATCH":"POST",item.id?"repos/"+repository+"/issues/comments/"+item.id:endpoint,"--input","-"],JSON.stringify({body:item.body}));
  }
  for(const id of plan.remove){
    if(!isCurrent())return;
    const current=api("repos/"+repository+"/issues/comments/"+id);
    if(Live.pageSlot(current,slug)===null)continue;
    if(!isCurrent())return;
    deleteComment("repos/"+repository+"/issues/comments",id,env.GH_TOKEN);
  }
}

function main(env = process.env) {
  const { GITHUB_REPOSITORY: repository, PR_NUMBER: pr, REQUEST_SHA: sha, CI_RUN_ID: run, RUNNER_TEMP: temp } = env;
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository) || !/^[1-9]\d*$/.test(pr) ||
    !/^[1-9]\d*$/.test(run) || !/^[a-f0-9]{40}$/.test(sha)) throw new Error("Invalid review identifiers");
  const endpoint = "repos/" + repository + "/pulls/" + pr;
  const isCurrent = () => {
    const pull = api(endpoint);
    return pull.state === "open" && pull.head.sha === sha;
  };
  if (!isCurrent()) return;
  const artifacts = api("repos/" + repository + "/actions/runs/" + run + "/artifacts?per_page=100",false,env.GH_READ_TOKEN).artifacts;
  const findings = [];
  let completeReports = 0;
  for (const name of reportNames) {
    if (!artifacts.some(item => item.name === name && !item.expired && item.size_in_bytes <= 4 * 1024 * 1024)) continue;
    const directory = fs.mkdtempSync(path.join(temp, "template-diagnostics-"));
    try {
      gh(["run", "download", run, "--repo", repository, "--name", name, "--dir", directory],undefined,env.GH_READ_TOKEN);
      const file = path.join(directory, "diagnostics.json");
      const stat = fs.lstatSync(file, { throwIfNoEntry: false });
      if (!stat?.isFile() || stat.size > 8 * 1024 * 1024) continue;
      const report = JSON.parse(fs.readFileSync(file, "utf8"));
      if (report.version === 1 && Array.isArray(report.diagnostics)) {
        findings.push(...report.diagnostics);
        if (Array.isArray(report.changedFiles) && !report.diagnostics.some(item => !item || item.infrastructure))
          completeReports++;
      }
    } finally {
      fs.rmSync(directory, { recursive: true, force: true });
    }
  }
  // An empty, complete report is meaningful: all previous findings may be fixed.
  // Missing or incomplete reports must not silently succeed or clear findings.
  if (completeReports !== reportNames.length) throw Error("Incomplete diagnostic reports");
  const files = api(endpoint + "/files?per_page=100", true);
  const pull = api(endpoint);
  if (pull.state !== "open" || pull.head.sha !== sha) return;
  const complete = completeReports === reportNames.length && files.length === pull.changed_files;
  const {inline:desired,outside}=Live.split(findings,files);
  const appSlug = env.REVIEW_APP_SLUG || "";
  if (!/^[a-z0-9][a-z0-9-]*$/i.test(appSlug)) throw new Error("Missing authenticated review App identity");
  const plan = reconcile(desired, reviewThreads(repository, pr), complete, files, appSlug, sha);
  console.log("Review reconciliation: "+desired.size+" inline findings, "+outside.length+" outside diff, "+plan.remove.length+" stale bot-only threads; complete: "+complete);
  // Do not publish partial file inventories or retire existing findings.
  // On a complete scan remove superseded bot-only threads before publishing replacements.
  if(!complete)throw Error("Incomplete diagnostic or PR file inventory");
  for(const id of plan.remove){
    if(!isCurrent())return;
    const current=graphql(`query($id:ID!) { node(id:$id) {
      ... on PullRequestReviewThread { id comments(first:1) { totalCount nodes { databaseId body author { __typename login } } } }
    } }`,{id}).node;
    if(!current||current.comments.totalCount!==1||!owned(current,appSlug))continue;
    const root=current.comments.nodes[0];
    const legacy=root.author.login.toLowerCase().replace(/\[bot\]$/,"")==="github-actions";
    if(!isCurrent())return;
    deleteComment("repos/"+repository+"/pulls/comments",root.databaseId,legacy?env.GH_READ_TOKEN:env.GH_TOKEN);
  }
  // Publish native review comments directly, not a submitted review with a
  // persistent conversation body. Both line and file findings are independently
  // reconcilable by their existing ownership marker.
  submitComments(plan.comments, isCurrent, sha, payload => {
    gh(["api","--method","POST",endpoint+"/comments","--input","-"],JSON.stringify(payload));
  });
  // Unchanged files remain in the CI reports and quality gate. Retire only
  // legacy marked conversation pages after successful native publication.
  syncPages(repository,pr,[],appSlug,isCurrent,env);

}

function submitComments(comments, isCurrent, sha, submit) {
  for (const comment of comments) {
    if (!isCurrent()) return;
    submit({...comment, commit_id:sha});
  }
}

module.exports = { commentsFor, submitComments, reconcile, deleteComment, owned };
if (require.main === module) {
  try { main(); }
  catch (error) { console.error("Could not publish inline review findings:", error.message || error); process.exitCode = 1; }
}
