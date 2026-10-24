-- ci/validation/tests/modularity.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local Registrations = require("../../../libraries/testing/registrations")
local Workflows = require("@registry/workflows")
local Validation = require("../workflows")
local Base64 = require("../../../libraries/bootstrap/base64")
local Editor = require("../../integration/configure-editor")
local Process = require("@lune/process")

--# Helpers

local function evaluate(kind: string): boolean
	if kind == "editor" then
		local function workspace(_path: string): string
			return '{"folders":[{"path":"../.."}],"settings":{}}'
		end
		local path = Editor.DiscoverWorkspace({ "config/vscode/renamed.code-workspace" }, workspace)
		assert(path == "config/vscode/renamed.code-workspace")
		assert(not pcall(Editor.DiscoverWorkspace, { "one.code-workspace", "two.code-workspace" }, workspace))
		local calls = 0
		local function read(file: string): string
			return if file:match("%.json$") then "{}" else "MZ-native-binary"
		end
		local function probe(_path: string): Process.Execution
			calls += 1
			return { ok = true, code = 0, stdout = "act version fixture", stderr = "" }
		end
		assert(
			Editor.DiscoverExecutor("fixture-tools", { "renamed-command", "data.json" }, read, probe)
				== "fixture-tools/renamed-command"
		)
		assert(calls == 1)
		assert(not pcall(Editor.DiscoverExecutor, "fixture-tools", { "first", "second" }, read, probe))
		assert(not pcall(Editor.DiscoverExecutor, "fixture-tools", { "../outside" }, read, probe))
		return true
	end
	if kind == "children" then
		local executed = 0
		local modules: { [string]: unknown } = {
			["ci/new/location/renamed"] = {
				Registration = { Id = "stable.check", Kind = "test", Group = "Example" },
				Run = function()
					executed += 1
				end,
			},
			["ci/new/location/added"] = {
				Registration = { Id = "new.check", Kind = "test", Group = "Example" },
				Run = function()
					executed += 1
				end,
			},
		}
		local function read(_path: string): string
			return "\nChild.Registration = {}\n"
		end
		local function load(path: string): unknown
			return modules[path]
		end
		local checks = Registrations.Discover(
			{ "ci/new/location/renamed.luau", "ci/new/location/added.luau" },
			read,
			load,
			nil,
			nil
		)
		assert(#checks == 2 and executed == 0, "discovery executed checks")
		for _, check in checks do
			check.Run()
		end
		assert(executed == 2 and checks[1].id == "new.check" and checks[2].id == "stable.check")
		modules["ci/new/location/added"] = modules["ci/new/location/renamed"]
		assert(
			not pcall(
				Registrations.Discover,
				{ "ci/new/location/added.luau", "ci/new/location/renamed.luau" },
				read,
				load,
				nil,
				nil
			)
		)
		assert(not pcall(Registrations.Discover, { "../outside.luau" }, read, load, nil, nil))
		modules["ci/new/location/added"] =
			{ Registration = { Id = "bad", Kind = "test", Group = "Example" }, Run = "invalid" }
		assert(not pcall(Registrations.Discover, { "ci/new/location/added.luau" }, read, load, nil, nil))
		return true
	end
	local original = Workflows.Read()
	local paths: { string } = {}
	local source: { [string]: string } = {}
	local rename: { [string]: string } = {}
	for index, document in original.documents do
		rename[document.path] = `.github/workflows/renamed-{index}.yaml`
	end
	for _, document in original.documents do
		local contents = document.source
		for from, to in rename do
			local pattern = from:gsub("(%W)", "%%%1")
			contents = contents:gsub(pattern, to)
		end
		local path = assert(rename[document.path])
		table.insert(paths, path)
		source[path] = contents
	end
	local function read(path: string): string
		return assert(source[path], `missing fixture {path}`)
	end
	local catalogue = Workflows.Discover(paths, read)
	if kind == "workflows" then
		assert(catalogue.pr.path ~= original.pr.path and catalogue.pipeline.path ~= original.pipeline.path)
		Validation.CheckPRBoundaries(catalogue.pr.value, catalogue)
		Validation.CheckEntrypoints(catalogue.source.value, catalogue.manual.value, catalogue)
		local filename = assert(catalogue.manual.path:match("([^/]+)$"))
		assert(Workflows.DispatchPath(catalogue.manual):find(filename, 1, true) ~= nil)
		local duplicate = ".github/workflows/duplicate.yaml"
		source[duplicate] = catalogue.pipeline.source
		table.insert(paths, duplicate)
		assert(not pcall(Workflows.Discover, paths, read), "ambiguous pipeline accepted")
		return true
	elseif kind == "remote" then
		local calls = 0
		local remote = Workflows.Remote(function(endpoint)
			calls += 1
			if endpoint == "/contents/.github/workflows?ref=trusted" then
				local entries = {}
				for _, path in paths do
					table.insert(entries, { type = "file", path = path })
				end
				return entries
			end
			local path = assert(endpoint:match("^/contents/(.-)%?ref=trusted$"))
			return { content = Base64.Encode(read(path)) }
		end, "trusted")
		assert(remote.manual.path == catalogue.manual.path and calls == #paths + 1)
		assert(Workflows.HostedEntry(catalogue.source.path, "push", read))
		assert(Workflows.HostedEntry(catalogue.manual.path, "workflow_dispatch", read))
		assert(not Workflows.HostedEntry(catalogue.pr.path, "workflow_dispatch", read))
		assert(not Workflows.HostedEntry("../outside.yml", "push", function()
			error("unsafe read")
		end))
		assert(not pcall(Workflows.DispatchPath, catalogue.pr))
		return true
	elseif kind == "missing" then
		local remaining = {}
		for _, path in paths do
			if path ~= catalogue.pr.path then
				table.insert(remaining, path)
			end
		end
		assert(not pcall(Workflows.Discover, remaining, read), "missing PR contract silently skipped")
		return true
	end
	error(`unknown modularity fixture: {kind}`)
end

--# Declaration

return Test.new({
	Registration = { Id = "validation.modularity.tests", Group = "Configuration", Kind = "test" },
	Name = "Shape-based child discovery",
	Execute = evaluate,
	Cases = {
		{ Name = "Editor workspaces and executor children survive renamed outputs", Input = "editor", Expected = true },
		{ Name = "Renamed and added children keep their registration contracts", Input = "children", Expected = true },
		{ Name = "Workflow roles survive renamed files and reject ambiguity", Input = "workflows", Expected = true },
		{ Name = "Remote dispatch and hosted provenance use trusted shapes", Input = "remote", Expected = true },
		{ Name = "Missing mandatory workflow roles fail explicitly", Input = "missing", Expected = true },
	},
})
