import fs from "node:fs";
import path from "node:path";
import { contained, readJson } from "./contract.ts";

const marker = ".inherited.json";

// The rule runner and editor use a workspace-relative rules/ interface.
// Materialize a generated view of the installed dependency without owning rule source here.
export function refreshRuleView(workspace: string) {
	const manifest = readJson(contained(workspace, "dependencies/dependencies.json")) as {
		dependencies?: Record<string, { options: { commit: string; packagePath: string } }>;
	};
	const dependency = manifest.dependencies?.["tools.organizationRules"];
	if (!dependency) return;
	const source = contained(workspace, "dependencies/managed/" + dependency.options.packagePath);
	const target = contained(workspace, "rules");
	if (!fs.statSync(path.join(source, "luau"), { throwIfNoEntry: false })?.isDirectory())
		throw new Error("Installed organization rulebook is missing its Luau catalog");
	if (fs.existsSync(target) && !fs.statSync(path.join(target, marker), { throwIfNoEntry: false })?.isFile())
		throw new Error("Refusing to overwrite an existing non-generated rules directory");
	const stage = fs.mkdtempSync(path.join(workspace, ".rules-view-"));
	const next = path.join(stage, "next");
	const previous = path.join(stage, "previous");
	try {
		fs.cpSync(source, next, { recursive: true });
		fs.writeFileSync(path.join(next, marker), JSON.stringify({ commit: dependency.options.commit }) + "\n");
		if (fs.existsSync(target)) fs.renameSync(target, previous);
		try { fs.renameSync(next, target); }
		catch (error) {
			if (fs.existsSync(previous)) fs.renameSync(previous, target);
			throw error;
		}
	} finally {
		// Do not remove the backup if rollback itself failed.
		if (fs.existsSync(target) || !fs.existsSync(previous)) fs.rmSync(stage, { recursive: true, force: true });
	}
}
