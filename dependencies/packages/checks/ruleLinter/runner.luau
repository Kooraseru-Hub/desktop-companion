-- dependencies/packages/checks/ruleLinter/runner.luau
--!strict

const Diagnostic = require("@ruleLinter/diagnostic")
const Rule = require("@ruleLinter/rule")
const Json = require("@formats/json")

export type Module = {
	Create: ((Json.Value) -> Module)?,
	Check: ((Module, Rule.Context) -> { Diagnostic.Finding })?,
}

--- Load a workspace-relative rule module, propagating load failures.
local function loadRule(entry: string): Module
	local modulePath = "@workspace/" .. entry:gsub("/init%.luau$", ""):gsub("%.luau$", "")
	local loaded, result = pcall(require, modulePath)
	if not loaded then
		error(tostring(result), 0)
	end
	if type(result) ~= "table" then
		error("Rule module must return a table", 0)
	end
	return result
end

--- Instantiate a configured rule or validate an already constructed rule.
local function configure(module: Module, settings: Json.Value): Rule.Rule
	const create = module.Create
	const result = if type(create) == "function" then create(settings) else module
	if type(result) ~= "table" then
		error("Rule factory must return a table", 0)
	end
	const check = result.Check
	if type(check) ~= "function" then
		error("Rule does not implement Check", 0)
	end
	return Rule.new(function(context: Rule.Context): { Diagnostic.Finding }
		return check(result, context)
	end)
end

--- Evaluate a configured validator against each source, attributing failures to its identity.
local function check(validator: Rule.Rule, identity: string, sources: { Rule.Context }): { Diagnostic.Diagnostic }
	local diagnostics: { Diagnostic.Diagnostic } = {}
	for _, source in sources do
		local checked, findings = pcall(validator.Check, validator, source)
		if not checked then
			error("Rule " .. identity .. " failed while checking " .. source.path .. ": " .. tostring(findings), 0)
		end
		for _, finding in findings do
			table.insert(diagnostics, { path = source.path, rule = identity, finding = finding })
		end
	end
	return diagnostics
end

--- Load and evaluate the selected rules in order and aggregate their diagnostics.
local function run(entries: { string }, sources: { Rule.Context }): { Diagnostic.Diagnostic }
	local diagnostics: { Diagnostic.Diagnostic } = {}
	for _, entry in entries do
		local directory = entry:gsub("/validation/init%.luau$", ""):gsub("/validation%.luau$", "")
		local identity = "luau/" .. (directory:match("[^/]+$") or directory)
		for _, diagnostic in check(configure(loadRule(entry), nil), identity, sources) do
			table.insert(diagnostics, diagnostic)
		end
	end
	return diagnostics
end

return { Load = loadRule, Configure = configure, Check = check, Run = run }
