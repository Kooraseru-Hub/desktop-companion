"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { read } = require("./result.cjs");

async function persist(store, directory, context) {
    read(path.join(directory, "result.json"), { ...context, scope: "source" });
    const prefix = "benchmarks/attempts/" + context.head + "/" + context.run + "-" + context.attempt;
    const files = {};
    for (const name of ["result.json", "comparison.svg"]) {
        files[name] = await store.put(prefix, path.join(directory, name));
    }
    return { version: 1, ...context, files };
}

async function main(env) {
    if (env.GITHUB_ACTIONS !== "true" || env.ACT === "true" ||
        !["push", "workflow_dispatch"].includes(env.GITHUB_EVENT_NAME) ||
        !env.CI_DEFAULT_BRANCH || env.GITHUB_REF !== "refs/heads/" + env.CI_DEFAULT_BRANCH)
        throw Error("Source benchmark storage requires a trusted default-branch run");
    const directory = "build/source-benchmark";
    const context = { head: env.GITHUB_SHA, run: env.GITHUB_RUN_ID, attempt: env.GITHUB_RUN_ATTEMPT,
        repository: env.GITHUB_REPOSITORY };
    const storage = require(path.resolve("dependencies/managed/packages/ci-packages/storage/storage.cjs"));
    const config = await storage.load(context.repository);
    const result = await storage.withDrive(config, context.repository, store => persist(store, directory, context), env);
    if (env.GITHUB_EVENT_NAME === "push" && context.attempt === "1") {
        fs.mkdirSync("build/published-benchmark", { recursive: true });
        fs.copyFileSync(path.join(directory, "comparison.svg"), "build/published-benchmark/comparison.svg");
        fs.writeFileSync("build/published-benchmark/published.json", JSON.stringify(result, null, 2) + "\n");
        fs.appendFileSync(env.GITHUB_OUTPUT, "publish=true\n");
    }
}
if (require.main === module) main(process.env).catch(error => { console.error(error.message); process.exitCode = 1; });
module.exports = { persist };
