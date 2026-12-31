"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { parseRepositoryRemote, targetRepository, identity, analyze, present } = require("./readiness.cjs");

test("origin parser supports HTTPS and SSH without using a network connection", () => {
  assert.equal(parseRepositoryRemote("https://github.com/Example/Project.git"), "Example/Project");
  assert.equal(parseRepositoryRemote("git@github.com:Example/Project.git"), "Example/Project");
  assert.equal(parseRepositoryRemote("ssh://git@github.com/Example/Project.git"), "Example/Project");
  assert.equal(parseRepositoryRemote("https://example.com/not-github"), null);
});
test("repository target is scoped to [github] and may use current", () => {
  assert.equal(targetRepository('[github]\nrepository = "current"\n\n[github.aliases]\nexample = "foo/bar"\n'), "current");
  assert.equal(targetRepository('[github]\nrepository = "a/b"\n[github.bootstrap]\n'), "a/b");
});
test("event context handles custom default branch without hardcoded source", () => {
  const context = identity({ GITHUB_REPOSITORY: "Other/Repository", CI_DEFAULT_BRANCH: "development" }, __dirname);
  assert.deepEqual(context, { repository: "Other/Repository", defaultBranch: "development" });
});
test("new repository readiness requires no hosted credentials", () => {
  const report = analyze(undefined, { GITHUB_REPOSITORY: "Other/Repository", CI_DEFAULT_BRANCH: "development" });
  assert.equal(report.ready, true, present(report));
  assert.equal(report.configuredRepository, "current");
  assert.equal(report.defaultBranch, "development");
  assert.equal(report.publicationEnabled, true);
  assert.match(present(report), /Source publishes configured GitHub targets/);
});

test("a hostless consumer can omit generated branch records", t => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "ci-readiness-"));
  t.after(() => fs.rmSync(directory, {recursive:true, force:true}));
  const paths = [".github/workflows/ci.yml", ".github/workflows/source.yml", ".github/workflows/manual.yml",
    "dependencies/dependencies.json", "dependencies/dependencies.lock", ".github/config/template.json", ".github/config/targets.toml"];
  for (const file of paths) {
    fs.mkdirSync(path.dirname(path.join(directory,file)), {recursive:true});
    fs.copyFileSync(file,path.join(directory,file));
  }
  const report = analyze(directory, {GITHUB_REPOSITORY:"Other/Repository", CI_DEFAULT_BRANCH:"development"});
  assert.equal(report.ready,true,present(report));
  assert.equal(report.generatedBranchConfigured,false);
});
