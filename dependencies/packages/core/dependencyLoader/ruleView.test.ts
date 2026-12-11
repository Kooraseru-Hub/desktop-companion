import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { refreshRuleView } from "./ruleView.ts";

test("materializes the pinned rulebook and replaces only generated views", t => {
	const root = fs.mkdtempSync(path.join(os.tmpdir(), "organization-rules-"));
	t.after(() => fs.rmSync(root, { recursive: true, force: true }));
	const source = path.join(root, "dependencies/managed/packages/organization-rules");
	fs.mkdirSync(path.join(source, "luau"), { recursive: true });
	const commit = "a".repeat(40);
	const manifest = path.join(root, "dependencies/dependencies.json");
	fs.writeFileSync(manifest, JSON.stringify({ dependencies: { "tools.organizationRules": { options: { commit, packagePath: "packages/organization-rules" } } } }));
	fs.writeFileSync(path.join(source, "luau/README.md"), "first");
	const rules = path.join(root, "rules");
	fs.mkdirSync(rules);
	assert.throws(() => refreshRuleView(root), /non-generated/);
	fs.rmdirSync(rules);
	refreshRuleView(root);
	assert.equal(fs.readFileSync(path.join(rules, "luau/README.md"), "utf8"), "first");
	assert.equal(JSON.parse(fs.readFileSync(path.join(rules, ".inherited.json"), "utf8")).commit, commit);
	fs.writeFileSync(path.join(source, "luau/README.md"), "second");
	refreshRuleView(root);
	assert.equal(fs.readFileSync(path.join(rules, "luau/README.md"), "utf8"), "second");
});
