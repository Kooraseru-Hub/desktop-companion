-- ci/validation/run.luau
--!strict

local Validate = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Datetime = require("@lune/datetime")
local Test = require("../libraries/testing/test")
local Request = require("../integration/request")
local Rules = require("../libraries/registry/rules")
local Registry = require("./registry")

--# Helpers

local function append(path: string, text: string)
	Fs.writeFile(path, (if Fs.isFile(path) then Fs.readFile(path) else "") .. text)
end

--# Functions

function Validate.Run(onStage: ((string, boolean) -> ())?)
	local controls = Request.Read()
	local revision = Process.exec("git", { "rev-parse", "HEAD" })
	assert(revision.ok, "cannot identify controller revision")
	local suiteReports: { Test.Report } = {}

	local groups = Registry.Groups(function(report)
		table.insert(suiteReports, report)
	end, false)

	local evidence = {
		suites = suiteReports,

		controller_sha = revision.stdout:gsub("%s+$", ""),
		tested_sha = Process.env.CI_TESTED_SHA,
		controls = controls,
		created_at = Datetime.now():toIsoDate(),
		groups = {} :: { { name: string, checks: { { path: string, success: boolean, error: string? } } } },
		success = true,
	}
	local summary = {
		"\n## Validation results",
		"",
		"Scope: " .. controls.validation_scope,
		"",
		"| Suite | Result |",
		"| --- | --- |",
	}

	for _, group in groups do
		if controls.validation_scope ~= "All" and controls.validation_scope ~= group.name then
			continue
		end

		local checks = {}
		local passed = true

		if onStage then
			onStage(group.name, true)
		end

		for _, check in group.checks do
			local success, failure = pcall(check.Run, nil)
			passed = passed and success
			table.insert(
				checks,
				{ path = check.path, success = success, error = if success then nil else tostring(failure) }
			)
		end

		if onStage then
			onStage(group.name, false)
		end

		evidence.success = evidence.success and passed
		table.insert(evidence.groups, { name = group.name, checks = checks })
		table.insert(summary, "| " .. group.name .. " | " .. (if passed then "Passed" else "Failed") .. " |")
	end

	Fs.writeDir("build/results/evidence/validation")
	Fs.writeFile("build/results/evidence/validation/evidence.json", Serde.encode("json", evidence, true))

	if Process.env.GITHUB_STEP_SUMMARY and Process.env.GITHUB_STEP_SUMMARY ~= "" then
		append(Process.env.GITHUB_STEP_SUMMARY, table.concat(summary, "\n") .. "\n")
	end

	local path = "build/temp/work/releases/plan.json"

	if Fs.isFile(path) then
		local plan = Rules.Entries(Serde.decode("json", Fs.readFile(path)))
		plan.validation = evidence
		Fs.writeFile(path, Serde.encode("json", plan, true))
	end

	local failures = {}

	for _, group in evidence.groups do
		for _, check in group.checks do
			if not check.success then
				table.insert(failures, check.path .. ": " .. (check.error or "failed"))
			end
		end
	end

	assert(evidence.success, table.concat(failures, "\n"))
end

return Validate
