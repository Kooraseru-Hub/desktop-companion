"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { positions, blameLines, plan, existingKeys } = require("./source-publish.cjs");

const sha = "a".repeat(40);
const previous = "b".repeat(40);
const patch = "@@ -1,2 +1,2 @@\n old\n-removed\n+new\n@@ -8 +8 @@\n-x\n+y";
test("maps added source lines to commit diff positions across hunks", () => {
  assert.deepEqual([...positions(patch)], [[2, 3], [8, 6]]);
});

test("attributes accepted lines to their original commit and source line", () => {
  const blame = blameLines(sha + " 2 12 1\nfilename source/Example.luau\n\tnew\n" +
    previous + " 1 13 1\nfilename source/Example.luau\n\told");
  assert.equal(blame.get(12).original, 2);
  assert.equal(blame.get(13).sha, previous);
  const finding = {file:"source/Example.luau", line:12, source:"luau/types", severity:"warning", message:"Avoid explicit unknown"};
  const result = plan([finding, finding, {...finding,line:13}, {...finding,fixture:true},
    {...finding,severity:"off"}],new Set([sha]),()=>blame,()=>new Map([["source/Example.luau",positions(patch)]]));
  assert.equal(result.desired.size,1);
  assert.equal(result.missed.length,0);
  const [key, comment] = [...result.desired][0];
  assert.equal(comment.sha,sha);
  assert.equal(comment.position,3);
  assert.equal(existingKeys([{user:{type:"Bot",login:"reviewer[bot]"},body:comment.body}], "reviewer").has(key),true);
  assert.equal(existingKeys([{user:{type:"User",login:"reviewer[bot]"},body:comment.body}], "reviewer").size,0);
});

test("reports missing patch anchors rather than attaching to unrelated lines", () => {
  const finding = {file:"source/A.luau",line:4,source:"luau/types",severity:"warning",message:"unknown"};
  const result = plan([finding],new Set([sha]),()=>new Map([[4,{sha,original:4,file:finding.file}]]),()=>new Map());
  assert.equal(result.desired.size,0);
  assert.equal(result.missed.length,1);
});
