"use strict";
const {appendFileSync} = require("node:fs");
const {execFileSync} = require("node:child_process");

const sha = /^[a-f0-9]{40}$/;
const id = /^[1-9][0-9]{0,19}$/;
const levels = new Map([["triage", 1], ["write", 2], ["maintain", 3], ["admin", 4]]);
const protectedPath = path => /^(?:\.github|config|dependencies)(?:\/|$)|^CODEOWNERS$/i.test(path);
const deny = reason => ({allowed: false, reason});
const allow = (reason, base, head) => ({allowed: true, reason, base, head});
const human = user => user?.type === "User" && Number.isSafeInteger(user.id) &&
    /^[a-z0-9][a-z0-9-]{0,38}$/i.test(user.login ?? "");

function roles(read, repo) {
    const cache = new Map();
    return (user, minimum) => {
        if (!human(user)) return false;
        if (!cache.has(user.id)) {
            const permission = read(repo + "/collaborators/" + encodeURIComponent(user.login) + "/permission");
            // The legacy permission field represents Triage as Read. Use the effective role name.
            cache.set(user.id, permission?.user?.id === user.id ? levels.get(permission.role_name) : 0);
        }
        return (cache.get(user.id) ?? 0) >= levels.get(minimum);
    };
}

function reviews(rows, author, hasRole) {
    const latest = new Map();
    for (const review of rows) {
        const user = review.user;
        const state = review.state === "COMMENTED" && review.body?.trim() === "/benchmark approve" ?
            "APPROVED" : review.state;
        if (!["APPROVED", "CHANGES_REQUESTED", "DISMISSED"].includes(state) ||
            !review.submitted_at || !Number.isSafeInteger(review.id) || user?.id === author?.id ||
            !hasRole(user, "triage")) continue;
        if (!latest.has(user.id) || latest.get(user.id).id < review.id)
            latest.set(user.id, {...review, state});
    }
    return [...latest.values()];
}

function decide(request, read) {
    const {repo, ref, branch, event, pr, base, head, ci, runId, attempt} = request;
    const manual = event === "workflow_dispatch";
    if (!/^[a-z0-9_.-]+\/[a-z0-9_.-]+$/i.test(repo) || !branch ||
        ref !== "refs/heads/" + branch || !id.test(pr) || !sha.test(base) || !sha.test(head) ||
        base === head || (!manual && event !== "workflow_run")) return deny("Expected a current PR and exact head on the accepted branch.");
    const root = "repos/" + repo;
    const sameRepo = value => value?.full_name === repo;
    const pullPath = root + "/pulls/" + pr;
    const pull = read(pullPath);
    const rightPair = p => p?.state === "open" && p.draft === false && String(p.number) === pr &&
        p.head.sha === head && p.base.ref === branch &&
        sameRepo(p.base.repo) && sameRepo(p.head.repo);
    // GitHub's PR base SHA can lag the branch ref after an unrelated merge.
    // Read the current accepted ref directly before authorizing the exact pair.
    const currentBase = () => read(root + "/git/ref/heads/" + encodeURIComponent(branch))?.object?.sha === base;
    if (!rightPair(pull) || !currentBase()) return deny("The PR is not an open same-repository PR on this exact source and head.");

    const hasRole = roles(read, root);
    if (manual) {
        if (!id.test(runId) || !id.test(attempt)) return deny("GitHub did not supply the manual run identity.");
        const run = read(root + "/actions/runs/" + runId);
        if (run?.event !== "workflow_dispatch" || run.path !== ".github/workflows/manual.yml" ||
            run.head_sha !== base || run.head_branch !== branch || !sameRepo(run.head_repository) ||
            String(run.run_attempt) !== attempt || !hasRole(run.actor, "write") ||
            !hasRole(run.triggering_actor ?? (attempt === "1" ? run.actor : null), "write"))
            return deny("Manual benchmarks require Write or higher for the dispatcher and any rerun actor.");
    } else {
        if (!id.test(ci)) return deny("No qualifying Pull Request CI run.");
        const run = read(root + "/actions/runs/" + ci);
        if (run?.event !== "pull_request" || run.path !== ".github/workflows/ci.yml" ||
            run.status !== "completed" || run.conclusion !== "success" || run.head_sha !== head ||
            run.head_branch !== pull.head.ref || !sameRepo(run.head_repository) ||
            !Number.isSafeInteger(run.run_attempt) || run.run_attempt < 1 ||
            !(run.pull_requests?.length ? run.pull_requests.some(p => String(p.number) === pr) :
                run.display_title?.startsWith("PR #" + pr + " · "))) return deny("No qualifying exact-head Pull Request CI run.");
        const jobs = read(root + "/actions/runs/" + ci + "/attempts/" + run.run_attempt + "/jobs?per_page=100", true)
            .flatMap(page => page.jobs);
        if (!["CI Required", "Code Warnings"].every(name =>
            jobs.filter(job => job.name === name).length === 1 &&
            jobs.some(job => job.name === name && job.status === "completed" && job.conclusion === "success")))
            return deny("CI Required and Code Warnings must both pass.");
        const latest = reviews(read(pullPath + "/reviews?per_page=100", true).flat(), pull.user, hasRole);
        if (latest.some(review => review.state === "CHANGES_REQUESTED"))
            return deny("An eligible reviewer requested changes.");
        const reviewed = latest.some(review => review.state === "APPROVED" && review.commit_id === head);
        const own = run.actor?.id === pull.user?.id && hasRole(run.actor, "triage");
        if (!reviewed && !own) return deny("Automatic benchmarks require a Triage-or-higher author or exact-head reviewer.");
    }

    // Compare the immutable pair, not a mutable PR file listing. GitHub caps this list at 300.
    const files = read(root + "/compare/" + base + "..." + head + "?per_page=1")?.files;
    if (!Array.isArray(files) || files.length === 0 || files.length >= 300 ||
        files.some(file => typeof file.filename !== "string" ||
            (file.status === "renamed" && typeof file.previous_filename !== "string") ||
            [file.filename, file.previous_filename].some(path => typeof path === "string" && protectedPath(path))))
        return deny("Accept workflow, configuration, and CI dependency changes on source first; the exact file list must be complete.");
    if (!rightPair(read(pullPath)) || !currentBase()) return deny("Source or PR head changed during the check.");
    return allow(manual ? "The manual actors have Write or higher." :
        "The PR author or exact-head reviewer has Triage or higher.", base, head);
}

function gh(endpoint, all = false) {
    const result = execFileSync("gh", ["api", endpoint, ...(all ? ["--paginate", "--slurp"] : [])],
        {encoding: "utf8", timeout: 45000, maxBuffer: 16 * 1024 * 1024, stdio: ["ignore", "pipe", "pipe"]});
    return JSON.parse(result);
}

function main(env = process.env) {
    let result;
    try {
        result = decide({repo: env.GITHUB_REPOSITORY, ref: env.GITHUB_REF, branch: env.DEFAULT_BRANCH,
            event: env.GITHUB_EVENT_NAME, pr: env.PR, base: env.GITHUB_SHA, head: env.HEAD_SHA, ci: env.CI_RUN,
            runId: env.GITHUB_RUN_ID, attempt: env.GITHUB_RUN_ATTEMPT}, gh);
    } catch {
        result = deny("GitHub could not verify PR state or repository roles. No benchmark was authorized.");
    }
    const summary = "**" + (result.allowed ? "Continue" : "Block") + ":** " + result.reason + "\n";
    appendFileSync(env.GITHUB_STEP_SUMMARY, summary);
    appendFileSync(env.GITHUB_OUTPUT, "allowed=" + result.allowed + "\nbase=" + (result.base ?? "") +
        "\nhead=" + (result.head ?? "") + "\n");
}

if (require.main === module) main();
module.exports = {decide};
