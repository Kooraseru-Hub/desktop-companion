"use strict";

const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { setTimeout: wait } = require("node:timers/promises");
const { read } = require("./result.cjs");

const id = /^[1-9][0-9]{0,19}$/;
const sha = /^[0-9a-f]{40}$/;
const repo = /^[\w.-]+\/[\w.-]+$/;
const alias = ({repositoryId, pr}) => "r" + repositoryId + "-bench-pr-" + pr;
const imagePath = ({head, run, attempt}) => head + "/" + run + "-" + attempt + "/comparison.svg";
const extraPath = value => value.replace(/\/comparison\.svg$/, "/comparison-extra.svg");
const title = "<title>PR benchmark chart</title>";

function imageAddress(value, context) {
    if (typeof value !== "string" || !repo.test(context.repository) ||
        ![context.repositoryId, context.pr, context.run, context.attempt].every(x => id.test(x)) ||
        !sha.test(context.head)) return false;
    const prefix = "https://" + alias(context) + ".";
    const suffix = ".pages.dev/" + context.repository + "/" + imagePath(context);
    return value.startsWith(prefix) && value.endsWith(suffix) &&
        /^[a-z0-9-]+$/.test(value.slice(prefix.length, -suffix.length));
}

async function publish(context, directory, deploy, request = fetch) {
    const { repository, pr, head, base, run, attempt } = context;
    read(path.join(directory, "result.json"), { scope: "pr", repository, pr, head, base, run, attempt });
    const images = {"comparison.svg":fs.readFileSync(path.join(directory,"comparison.svg"),"utf8")};
    const extra = path.join(directory,"comparison-extra.svg");
    if (fs.existsSync(extra)) images["comparison-extra.svg"]=fs.readFileSync(extra,"utf8");
    return publishValidated(context,images,deploy,request);
}

// The caller establishes the receipt and current PR identity before publishing.
// Only the already-rendered static images enter the Pages deployment.
async function publishValidated(context, files, deploy, request = fetch) {
    const primary = imagePath(context);
    const permitted = new Map([["comparison.svg",primary],["comparison-extra.svg",extraPath(primary)]]);
    if (!imageAddress("https://"+alias(context)+".verification.pages.dev/"+context.repository+"/"+primary,context) ||
        !Object.hasOwn(files,"comparison.svg") || Object.keys(files).some(name=>!permitted.has(name)))
        throw Error("Unexpected benchmark image inventory");
    const images=Object.entries(files).map(([name,image])=>[permitted.get(name),image]);
    for (const [, image] of images) {
        if (typeof image !== "string" || Buffer.byteLength(image)>2*1024*1024 || !image.startsWith("<svg ") || /<(?:script|foreignObject|iframe|a|image)\b|\s(?:on[a-z]+|(?:xlink:)?href)\s*=|@import|url\(\s*[^#]/i.test(image))
            throw Error("Expected the static ECharts SVG");
    }
    const staging = fs.mkdtempSync(path.join(os.tmpdir(), "benchmark-preview-"));
    try {
        fs.writeFileSync(path.join(staging, "index.html"), "<!doctype html>" + title);
        for (const [relative, image] of images) {
            const file = path.join(staging, relative);
            fs.mkdirSync(path.dirname(file), { recursive: true });
            fs.writeFileSync(file, image);
        }
        const prefix = await deploy(alias(context), staging);
        const url = prefix + primary;
        if (!imageAddress(url, context)) throw Error("Unexpected benchmark image URL");
        for (let trial = 0; trial < 6; trial++) {
            const matches = await Promise.all(images.map(async ([relative, image]) => {
                const result = await request(prefix + relative, { redirect: "error", signal: AbortSignal.timeout(5000) }).catch(() => null);
                return result?.ok && result.headers.get("content-type")?.startsWith("image/svg+xml") &&
                    await result.text() === image;
            }));
            if (matches.every(Boolean)) return url;
            if (trial < 5) await wait(2500);
        }
        throw Error("The published images did not match the benchmark artifact");
    } finally {
        fs.rmSync(staging, { recursive: true, force: true });
    }
}

async function main(env = process.env, mode = process.argv[2]) {
    const context = { repository: env.GITHUB_REPOSITORY, repositoryId: env.GITHUB_REPOSITORY_ID,
        pr: env.BENCHMARK_PR, head: env.BENCHMARK_HEAD, base: env.BENCHMARK_BASE,
        run: env.GITHUB_RUN_ID, attempt: env.GITHUB_RUN_ATTEMPT };
    if (env.GITHUB_ACTIONS !== "true" || env.GITHUB_EVENT_NAME !== "workflow_run" ||
        !env.CI_DEFAULT_BRANCH || env.GITHUB_REF !== "refs/heads/" + env.CI_DEFAULT_BRANCH ||
        !repo.test(context.repository) || ![context.repositoryId, context.pr].every(x => id.test(x)) || !sha.test(context.head))
        throw Error("Benchmark image deployment requires trusted PR follow-up");
    const pr = JSON.parse(execFileSync("gh", ["api", "repos/" + context.repository + "/pulls/" + context.pr], { encoding: "utf8" }));
    if (pr.head.sha !== context.head || pr.head.repo?.full_name !== context.repository ||
        pr.base.repo?.full_name !== context.repository || pr.base.ref !== env.CI_DEFAULT_BRANCH) return;
    const dir = path.resolve("dependencies/managed/packages/ci-packages/documentation");
    const { settings } = require(path.join(dir, "config.cjs"));
    const { cloudflareDeploy, verifyProjectHost } = require(path.join(dir, "publish.cjs"));
    const config = settings("config/benchmark-previews.toml", env);
    if (!config.enabled || !config.shared) throw Error("Expected the existing shared Pages preview");
    const deploy = (branch, directory, remove = false) => cloudflareDeploy(config,
        { alias: branch, sha: context.head, remove }, { ...env, GITHUB_OUTPUT: "", PREVIEW_DIRECTORY: directory });
    if (mode === "retire") {
        if (pr.state !== "closed") return;
        const host = await verifyProjectHost(config, env);
        const latest = await fetch("https://" + alias(context) + "." + host + config.base,
            { redirect: "follow", signal: AbortSignal.timeout(15000) });
        if ([404, 410].includes(latest.status)) return;
        if (!latest.ok) throw Error("Unable to check the existing benchmark image deployment");
        const index = await latest.text();
        if (index.includes(title) || index.includes("<title>Paired Roblox benchmark</title>"))
            await deploy(alias(context), undefined, true);
        return;
    }
    if (pr.state !== "open" || pr.draft || env.GITHUB_SHA !== context.base) return;
    const ref = JSON.parse(execFileSync("gh", ["api", "repos/" + context.repository + "/git/ref/heads/" +
        encodeURIComponent(env.CI_DEFAULT_BRANCH)], { encoding: "utf8" }));
    if (ref?.object?.sha !== context.base) return;
    const url = await publish(context, "build/pr-benchmark", deploy);
    fs.appendFileSync(env.GITHUB_OUTPUT, "image=" + url + "\n");
    if (fs.existsSync("build/pr-benchmark/comparison-extra.svg"))
        fs.appendFileSync(env.GITHUB_OUTPUT, "extra_image=" + extraPath(url) + "\n");
}
if (require.main === module) main().catch(error => { console.error(error.message); process.exitCode = 1; });
module.exports = { imageAddress, publish, publishValidated };
