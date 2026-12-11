"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");

const SHA = /^[a-f0-9]{40}$/;
const severities = new Set(["error", "warning", "information"]);
const limit = 50;

function safePath(file) {
  return typeof file === "string" && file.length > 0 &&
    !/[\x00-\x1f\x7f\\]/.test(file) && !file.startsWith("/") &&
    !file.split("/").some(part => !part || part === "." || part === "..");
}

// GitHub commit comments use diff positions, not absolute source line numbers.
function positions(patch) {
  const result = new Map();
  let position = -1, line = null;
  for (const entry of patch.split("\n")) {
    const hunk = /^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(entry);
    if (hunk) {
      position++;
      line = Number(hunk[1]);
    } else if (line !== null) {
      if (entry.startsWith("+")) result.set(line++, ++position);
      else if (entry.startsWith(" ")) { line++; position++; }
      else if (entry.startsWith("-") || entry.startsWith("\\ No newline")) position++;
    }
  }
  return result;
}

function blameLines(output) {
  const result = new Map();
  let entry;
  for (const line of output.split("\n")) {
    const header = /^([a-f0-9]{40}) (\d+) (\d+)(?: \d+)?$/.exec(line);
    if (header) entry = { sha: header[1], original: Number(header[2]), current: Number(header[3]) };
    else if (entry && line.startsWith("filename ")) entry.file = line.slice(9);
    else if (entry && line.startsWith("\t")) {
      if (safePath(entry.file) && !entry.file.startsWith('"')) result.set(entry.current, entry);
      entry = undefined;
    }
  }
  return result;
}

function plan(findings, introduced, blame, patches) {
  const desired = new Map();
  const missed = [];
  for (const item of findings) {
    if (!item || item.fixture || item.infrastructure || !severities.has(item.severity) ||
        !safePath(item.file) || !Number.isSafeInteger(item.line) || item.line < 1 ||
        typeof item.source !== "string" || typeof item.message !== "string") continue;
    const anchor = blame(item.file).get(item.line);
    if (!anchor) { missed.push(item); continue; }
    if (!introduced.has(anchor.sha)) continue;
    const patch = patches(anchor.sha).get(anchor.file);
    const position = patch?.get(anchor.original);
    if (position === undefined) { missed.push(item); continue; }
    const text = (item.source + " [" + item.severity + "]\n" + item.message)
      .replace(/[\x00-\x1f\x7f\u202a-\u202e\u2066-\u2069~]/g, char => char === "\n" ? "\n" : " ").slice(0, 2000);
    const key = createHash("sha256").update(JSON.stringify([anchor.sha, anchor.file, position, text])).digest("hex");
    desired.set(key, {
      sha: anchor.sha, path: anchor.file, position,
      body: "<!-- template-source-review:" + key + " -->\n~~~text\n" + text + "\n~~~",
    });
  }
  return { desired, missed };
}

function existingKeys(comments, slug) {
  const keys = new Set();
  for (const comment of comments) {
    if (comment.user?.type !== "Bot" || comment.user.login?.toLowerCase() !== slug.toLowerCase() + "[bot]") continue;
    const match = /^<!-- template-source-review:([a-f0-9]{64}) -->\n/.exec(comment.body || "");
    if (match) keys.add(match[1]);
  }
  return keys;
}

function git(args) {
  return execFileSync("git", args, { encoding: "utf8", timeout: 60000, maxBuffer: 64 * 1024 * 1024 });
}

function api(endpoint, paginate = false, body) {
  return JSON.parse(execFileSync("gh", ["api", endpoint, ...(paginate ? ["--paginate", "--slurp"] : []),
    ...(body ? ["--method", "POST", "--input", "-"] : [])], {
    input: body ? JSON.stringify(body) : undefined,
    encoding: "utf8", timeout: 45000, maxBuffer: 32 * 1024 * 1024,
  }));
}

function memo(load) {
  const cache = new Map();
  return key => {
    if (!cache.has(key)) cache.set(key, load(key));
    return cache.get(key);
  };
}

async function main(env = process.env) {
  const { GITHUB_REPOSITORY: repository, GITHUB_SHA: sha, SOURCE_REVIEW_BEFORE: before, SOURCE_REVIEW_APP_SLUG: slug } = env;
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository || "") || !SHA.test(sha || "") ||
      !SHA.test(before || "") || !/^[a-z0-9][a-z0-9-]*$/i.test(slug || ""))
    throw new Error("Invalid accepted-source review context");
  if (git(["rev-parse", "HEAD"]).trim() !== sha) throw new Error("Accepted-source checkout mismatch");
  if (/^0+$/.test(before)) { console.log("Initial branch creation; no previous revision to reconcile."); return; }
  const introduced = new Set(git(["rev-list", before + ".." + sha]).split("\n").filter(Boolean));
  const report = JSON.parse(fs.readFileSync(path.join("build", "source-rule-findings", "diagnostics.json"), "utf8"));
  if (report.version !== 1 || report.audit !== "rules" || report.base !== null ||
      !Array.isArray(report.diagnostics) || report.diagnostics.some(item => !item || item.infrastructure))
    throw new Error("Missing or incomplete accepted-source rule audit");
  const base = "repos/" + repository;
  const blame = memo(file => {
    // Ignore generated or untracked diagnostics; never blame an arbitrary path.
    try { return blameLines(git(["blame", "--line-porcelain", sha, "--", file])); }
    catch { return new Map(); }
  });
  const patches = memo(commit => {
    const pages = api(base + "/commits/" + commit + "?per_page=100", true);
    if (!Array.isArray(pages) || pages.some(page => page.sha !== commit || !Array.isArray(page.files)))
      throw new Error("Invalid commit diff response");
    return new Map(pages.flatMap(page => page.files).filter(file => typeof file.patch === "string")
      .map(file => [file.filename, positions(file.patch)]));
  });
  const { desired, missed } = plan(report.diagnostics, introduced, blame, patches);
  const existing = memo(commit => existingKeys(api(base + "/commits/" + commit + "/comments?per_page=100", true).flat(), slug));
  const pending = [...desired].filter(([key, item]) => !existing(item.sha).has(key));
  let posted = 0;
  for (const [, item] of pending.slice(0, limit)) {
    const { sha: commit, ...payload } = item;
    const result = api(base + "/commits/" + commit + "/comments", false, payload);
    if (result.commit_id !== commit || result.path !== payload.path || result.position !== payload.position)
      throw new Error("GitHub did not confirm the requested comment anchor");
    posted++;
    if (posted < Math.min(limit, pending.length)) await new Promise(resolve => setTimeout(resolve, 1000));
  }
  console.log("Accepted source review: " + desired.size + " findings, " + posted + " new comments, " + (pending.length - posted) + " pending, " + missed.length + " unanchored.");
  if (missed.length || pending.length > posted) console.warn("::warning::Some diagnostics could not be published inline. See the Rules Audit artifact; rerun to publish remaining anchored comments.");
}

module.exports = { positions, blameLines, plan, existingKeys };
if (require.main === module) main().catch(error => { console.error(error.message); process.exitCode = 1; });
