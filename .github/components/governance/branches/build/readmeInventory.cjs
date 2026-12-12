"use strict";
const fs = require("node:fs");
const {execFileSync} = require("node:child_process");
const Badge = require("../../../quality/reporting/badges.cjs");

function repositoryIdentity(environment = process.env, remote = () => execFileSync("git", ["config", "--get", "remote.origin.url"], {encoding:"utf8", stdio:["ignore","pipe","ignore"]}).trim()) {
  let value = environment.GITHUB_REPOSITORY;
  if (!value) {
    const origin = remote();
    const match = /^(?:https:\/\/github\.com\/|git@github\.com:|ssh:\/\/git@github\.com\/)([\w.-]+\/[\w.-]+?)(?:\.git)?\/?$/i.exec(origin);
    if (!match) throw Error("Set GITHUB_REPOSITORY or configure a GitHub origin");
    value = match[1];
  }
  if (!/^[A-Za-z0-9][A-Za-z0-9-]*\/[\w.-]+$/.test(value) || /\/(?:\.|\.\.)$/.test(value)) throw Error("Invalid GitHub repository identity");
  return value;
}

async function resolve(repository, descriptors, load = Badge.load) {
  if (!descriptors || typeof descriptors !== "object" || Array.isArray(descriptors)) throw Error("Badge inventory must be an object");
  for (const [name, descriptor] of Object.entries(descriptors)) {
    if (!/^[a-z]+$/.test(name) || !descriptor || typeof descriptor !== "object" || Array.isArray(descriptor) || typeof descriptor.label !== "string" || !descriptor.label || typeof descriptor.slot !== "string") throw Error("Invalid README badge descriptor: " + name);
    if (descriptor.github && (!["stars","forks"].includes(descriptor.github.metric) || typeof descriptor.github.label !== "string")) throw Error("Invalid live badge: " + name);
  }
  return {repository, images: Object.keys(descriptors).length ? Badge.inventory(await load(repository), descriptors, repository).github : {}};
}

async function main() {
  const file = "content/images/badges/sources.json";
  const descriptors = fs.existsSync(file) ? JSON.parse(fs.readFileSync(file,"utf8")) : {};
  console.log(JSON.stringify(await resolve(repositoryIdentity(), descriptors)));
}
if (require.main === module) main().catch(error => {console.error(error.message); process.exitCode = 1;});
module.exports = {repositoryIdentity, resolve};
