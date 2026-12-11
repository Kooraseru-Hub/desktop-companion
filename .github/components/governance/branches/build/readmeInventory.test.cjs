"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const {repositoryIdentity, resolve} = require("./readmeInventory.cjs");
const Badge = require("../../../quality/reporting/badges.cjs");
const snapshot = require("../../../../../tests/ci/fixtures/badge-theme.json");
const descriptors = require("../../../../../content/images/badges/sources.json");

test("repository identity derives from CI or ordinary GitHub remotes", () => {
  assert.equal(repositoryIdentity({GITHUB_REPOSITORY:"another-org/new-package"}),"another-org/new-package");
  for (const url of ["https://github.com/another-org/new-package.git","git@github.com:another-org/new-package.git","ssh://git@github.com/another-org/new-package"]) assert.equal(repositoryIdentity({},()=>url),"another-org/new-package");
  assert.throws(()=>repositoryIdentity({},()=>"https://example.com/a/b"),/GitHub origin/);
  assert.throws(()=>repositoryIdentity({GITHUB_REPOSITORY:"owner/.."}),/Invalid/);
});

test("README inventory uses the consuming repository and theme, not Template or Registry", async () => {
  const value = await resolve("other-org/new-package",descriptors,async repository=>{assert.equal(repository,"other-org/new-package");return snapshot;});
  assert.match(value.images.stars,/github\/other-org\/new-package\/stars\.svg/);
  assert.match(value.images.forks,/github\/other-org\/new-package\/forks\.svg/);
  assert.equal(new URL(value.images.documentation).searchParams.get("color"),snapshot.theme.groups.documentation["1"].color);
  assert.deepEqual(await resolve("other-org/new-package",{},async()=>{throw Error("Unexpected request");}),{repository:"other-org/new-package",images:{}});
  await assert.rejects(resolve("other-org/new-package",{invalid:{label:"bad",slot:"unknown.1"}},async()=>snapshot),/Unknown badge/);
});

test("theme configuration and theme resolve at one immutable revision without credentials", async () => {
  const calls = [];
  const result = await Badge.load("other-org/new-package",{resolveRevision:async()=>snapshot.revision,request:async(url,options)=>{calls.push(url);assert.equal(options.credentials,"omit");return {ok:true,json:async()=>url.endsWith("badges.json")?snapshot.config:snapshot.theme};}});
  assert.deepEqual(result,snapshot);
  assert.equal(calls.length,2);
  assert.ok(calls.every(url=>url.includes(snapshot.revision)));
});
