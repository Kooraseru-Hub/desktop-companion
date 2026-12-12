"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const branchRoot = "build/github/branches/main";
const directory = path.join(branchRoot, "benchmarks");
const marker = "<!-- published-source-benchmark -->";
const files = ["published.json", "comparison.svg"];

function previous(file) {
    const prior = spawnSync("git", ["show", "origin/main:benchmarks/" + file]);
    return prior.status === 0 ? prior.stdout : null;
}

function stage(root, incoming) {
    const readme = path.join(root, "README.md");
    if (!fs.existsSync(readme)) return;
    const text = fs.readFileSync(readme, "utf8");
    if (!text.includes(marker)) return;
    const old = files.map(previous);
    if (old.some(Boolean) && !old.every(Boolean)) throw Error("Incomplete published benchmark snapshot");
    const proposed = incoming ? files.map(file => fs.readFileSync(path.join(incoming, file))) : null;
    const oldCommit = old[0] && JSON.parse(old[0]).head;
    const snapshot = proposed && JSON.parse(proposed[0]).head !== oldCommit ? proposed : old;
    if (!snapshot.every(Boolean)) return;
    const output = root === branchRoot ? directory : path.join(root, "benchmarks");
    fs.mkdirSync(output, { recursive: true });
    files.forEach((file, i) => fs.writeFileSync(path.join(output, file), snapshot[i]));
    fs.writeFileSync(readme, text.replace(marker,
        '<p align="center"><img width="100%" src="benchmarks/comparison.svg" alt="Published source benchmark timings"></p>'));
}
if (require.main === module) stage(branchRoot, process.argv[2]);
