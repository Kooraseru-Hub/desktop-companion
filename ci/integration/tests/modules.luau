-- ci/integration/tests/modules.luau
--!strict

local ModuleTests = {}
ModuleTests.Registration = { Id = "validation.modules.tests", Group = "Access policy", Kind = "test" }

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Policy = require("../../validation/policy")
local Rules = require("@registry/rules")
local VerifyRepository = require("../../publication/repo/verify")

--# Constants

local REPOSITORY_TEST_ROOT = "build/temp/tests/repository-publication"

--# Helpers

local function probe(source: string, env: { [string]: string }?)
	local path = "build/temp/tests/modules/probe-" .. tostring(math.random(1, 1000000000)) .. ".luau"
	Fs.writeDir("build/temp/tests/modules")
	Fs.writeFile(path, "-- Generated module test.\n" .. source)
	local options: Process.ExecutionOptions = { env = env }
	local success, result = pcall(Process.exec, "lune", { "run", path }, options)
	Fs.removeFile(path)
	assert(success, tostring(result))
	assert(result.ok, result.stderr)
	assert(result.stdout == "", "module execution logged instead of returning")
end

--# Functions

function ModuleTests.Run()
	local definition = Policy.Read()
	local lines = {}
	local sentinels = {}

	for _, root in { "build/temp/tests/artifacts", "build/temp/tests/rules" } do
		Fs.writeDir(root)
		local sentinel = root .. "/import-preserved"
		Fs.writeFile(sentinel, "preserved")
		table.insert(sentinels, sentinel)
	end

	local success, failure = pcall(function()
		for _, file in Policy.CheckRepository(definition) do
			local modulePath = file:sub(1, -6)
			if modulePath:sub(-5) == "/init" then
				modulePath = modulePath:sub(1, -6)
			end
			table.insert(
				lines,
				"do\nlocal subject = require("
					.. Serde.encode("json", "../../../../" .. modulePath)
					.. ")\nassert(type(subject) == 'table')"
			)

			if not Policy.IsLibrary(file, definition) then
				table.insert(lines, "assert(type(subject.Run) == 'function')")
			end

			table.insert(lines, "end")
		end

		probe(table.concat(lines, "\n"), { RESULTS = "", ENABLED = "", RUNNER_TEMP = "", GITHUB_PATH = "" })

		for _, path in sentinels do
			assert(Fs.readFile(path) == "preserved", "module import reset its fixture")
		end

		probe(
			[[local Repository = require("../../../../ci/publication/repo/build")
local Config = require("../../../../libraries/registry/config")
local config = Config.Read()
config.repository.enabled = false
assert(not pcall(Repository.Generate, config, {source = "test", repository = "test"}, "build/temp/tests/repository-publication"))
]],
			{ RUNNER_TEMP = "", GITHUB_PATH = "", GITHUB_EVENT_NAME = "", CI_INPUT_REF = "" }
		)

		Fs.writeDir(REPOSITORY_TEST_ROOT)
		Fs.writeFile(REPOSITORY_TEST_ROOT .. "/stale-output", "stale")
		probe(
			[[local Repository = require("../../../../ci/publication/repo/build")
local Config = require("../../../../libraries/registry/config")
Repository.Generate(Config.Read(), Repository.Identity(), "build/temp/tests/repository-publication")]],
			{
				GITHUB_SHA = string.rep("a", 40),
				GITHUB_REPOSITORY = "fixture/project",
				GITHUB_EVENT_NAME = "",
				CI_INPUT_REF = "",
			}
		)
		assert(not Fs.isFile(REPOSITORY_TEST_ROOT .. "/stale-output"), "repository generation retained stale output")
		local publication =
			Rules.Entries(Serde.decode("json", Fs.readFile(REPOSITORY_TEST_ROOT .. "/publication.json")))
		assert(
			publication.source == string.rep("a", 40) and publication.repository == "fixture/project",
			"repository identity differs"
		)

		for _, file in Fs.readDir("ci/publication/repo/templates") do
			assert(
				Fs.readFile(REPOSITORY_TEST_ROOT .. "/" .. file)
					== Fs.readFile("ci/publication/repo/templates/" .. file),
				"repository template differs"
			)
		end

		for _, raw in
			Rules.Array(
				Rules.Entries(
					Rules.Entries(Serde.decode("json", Fs.readFile("ci/publication/repo/ruleset.json"))).publication
				).cases
			)
		do
			local case = Rules.Entries(raw)
			local source = case.source
			local repository = case.repository
			assert(source == nil or type(source) == "string", "invalid publication source fixture")
			assert(repository == nil or type(repository) == "string", "invalid publication repository fixture")
			local accepted = pcall(VerifyRepository.Check, case.record, source, repository)
			assert(accepted == case.valid, "publication identity case: " .. tostring(case.name))
		end
	end)

	if Fs.isDir(REPOSITORY_TEST_ROOT) then
		Fs.removeDir(REPOSITORY_TEST_ROOT)
	end

	for _, path in sentinels do
		if Fs.isFile(path) then
			Fs.removeFile(path)
		end
	end

	assert(success, tostring(failure))
end

return ModuleTests
