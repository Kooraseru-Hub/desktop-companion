"use strict";

const { execFileSync } = require("node:child_process");

function retire(repository, pr, api) {
    if (!/^[\w.-]+\/[\w.-]+$/.test(repository) || !/^[1-9][0-9]*$/.test(pr))
        throw Error("Invalid benchmark closure identity");
    const repo = "repos/" + repository;
    const closed = () => api("GET", repo + "/pulls/" + pr).state === "closed";
    if (!closed()) return;
    const pattern = new RegExp("^pr-benchmark-(?:raw-)?" + pr + "-[1-9][0-9]*-[1-9][0-9]*$");
    const candidates = api("GET", repo + "/actions/artifacts?per_page=100", true)
        .flatMap(page => page.artifacts).filter(artifact => pattern.test(artifact.name));
    for (const artifact of candidates) {
        if (!closed()) return;
        if (!Number.isSafeInteger(artifact.id) || artifact.id < 1) throw Error("Invalid artifact ID");
        api("DELETE", repo + "/actions/artifacts/" + artifact.id);
    }
    console.log("Removed " + candidates.length + " benchmark artifacts for PR #" + pr);
}

function api(method, route, paginate) {
    const output = execFileSync("gh", ["api", "--method", method, route, ...(paginate ? ["--paginate", "--slurp"] : [])],
        { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    return output ? JSON.parse(output) : null;
}
if (require.main === module) retire(process.env.GITHUB_REPOSITORY, process.env.BENCHMARK_PR, api);
module.exports = { retire };
