-- libraries/testing/registrations.luau
--!strict

local Registrations = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Shape = require("@registry/shape")
local Test = require("./test")

--# Types

export type Check = {
	id: string,
	kind: string,
	path: string,
	group: string,
	parent: string?,
	Run: (string?) -> (),
	cases: { string }?,
	children: { Check }?,
	suite: Test.Suite<unknown, unknown>?,
}
export type Group = { name: string, checks: { Check } }

--# Functions

-- Read registration declarations before loading trusted modules. Files without
-- an explicit registration are dependencies/entrypoints, never runnable children.
function Registrations.Discover(
	files: { string },
	read: (string) -> string,
	load: (string) -> unknown,
	onReport: ((Test.Report) -> ())?,
	localOnly: boolean?
): { Check }
	local checks: { Check } = {}
	local seen: { [string]: boolean } = {}
	local paths = table.clone(files)
	table.sort(paths)
	for _, rawPath in paths do
		local path = Shape.Relative(rawPath)
		if not path:match("%.luau$") then
			continue
		end
		local source = read(path)
		local declared = source:match("\n[%w_]+%.Registration%s*=%s*{") or source:match("\n%s+Registration%s*=%s*{")
		if not declared then
			continue
		end
		local value = load(path:sub(1, -6))
		assert(type(value) == "table", `registered child must export a module: {path}`)
		local module = value :: { [string]: unknown }
		assert(type(module.Registration) == "table", `missing registration export: {path}`)
		local raw = Shape.Object(module.Registration, { "Id", "Kind", "Group", "Parent" })
		local id = Shape.Text(raw.Id, "check ID")
		assert(not seen[id], `duplicate registered check: {id}`)
		seen[id] = true
		local kind = Shape.Text(raw.Kind, "check kind")
		assert(kind == "static" or kind == "test", `unsupported registered check kind: {kind}`)
		local group = Shape.Text(raw.Group, "check group")
		local parent = if raw.Parent == nil then nil else Shape.Text(raw.Parent, "parent check ID")
		assert(parent ~= id, "registered check cannot parent itself")
		assert(type(module.Run) == "function", `registered child needs Run: {path}`)
		local check: Check = { id = id, kind = kind, path = path, group = group, parent = parent, Run = function() end }
		if kind == "test" and type(module.Report) == "function" and type(module.Execute) == "function" then
			assert(type(module.Cases) == "table", `registered suite needs cases: {path}`)
			local suite = value :: Test.Suite<unknown, unknown>
			local names = {}
			for _, case in suite.Cases do
				table.insert(names, case.Name)
			end
			check.cases = names
			check.suite = suite
			check.Run = function(selected)
				suite:Run(onReport, selected)
			end
		else
			local invoke = if localOnly and type(module.LocalRun) == "function" then module.LocalRun else module.Run
			local execute = invoke :: () -> ()
			check.Run = function(selected)
				assert(selected == nil, "registered function has no named cases")
				execute()
			end
		end
		table.insert(checks, check)
	end
	return checks
end

function Registrations.Read(root: string, onReport: ((Test.Report) -> ())?, localOnly: boolean?): { Check }
	Shape.Relative(root)
	-- Executable registrations come from this trusted checkout, independently of
	-- CI_INPUT_REF used to inspect untrusted repository data during validation.
	local inventory =
		Process.exec("git", { "ls-files", "-co", "--exclude-standard", "--deduplicate", "-z", "--", root })
	assert(inventory.ok, `cannot discover registered children under {root}`)
	local files = {}
	for path in inventory.stdout:gmatch("[^%z]+") do
		if Fs.isFile(path) then
			table.insert(files, path)
		end
	end
	local load: (string) -> unknown = require
	return Registrations.Discover(files, Fs.readFile, function(path)
		return load(`../../{path}`)
	end, onReport, localOnly)
end

function Registrations.Groups(checks: { Check }): { Group }
	local groups: { [string]: Group } = {}
	local ids: { [string]: boolean } = {}
	for _, check in checks do
		assert(not ids[check.id], `duplicate check {check.id}`)
		ids[check.id] = true
	end
	local parents: { [string]: Check } = {}
	for _, check in checks do
		if not groups[check.group] then
			groups[check.group] = { name = check.group, checks = {} }
		end
		if not check.parent then
			table.insert(groups[check.group].checks, check)
			continue
		end
		assert(not ids[check.parent], `parent collides with registered child: {check.parent}`)
		local parent = parents[check.parent]
		if not parent then
			local created: Check = {
				id = check.parent,
				kind = "test",
				group = check.group,
				path = check.path:match("^(.*)/[^/]+$") or check.path,
				children = {},
				Run = function(_selected: string?) end,
			}
			parent = created
			parents[check.parent] = created
			table.insert(groups[check.group].checks, parent)
		end
		assert(parent.group == check.group, "parent cannot span validation groups")
		table.insert(assert(parent.children), check)
	end
	for _, parent in parents do
		local children = assert(parent.children)
		parent.Run = function(selected)
			assert(selected == nil, "select a child before selecting a test case")
			for _, child in children do
				child.Run()
			end
		end
	end
	local result: { Group } = {}
	for _, group in groups do
		table.sort(group.checks, function(a: Check, b: Check)
			return a.id < b.id
		end)
		table.insert(result, group)
	end
	table.sort(result, function(a: Group, b: Group)
		return a.name < b.name
	end)
	return result
end

return Registrations
