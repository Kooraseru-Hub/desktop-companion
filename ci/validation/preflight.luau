-- ci/validation/preflight.luau
--!strict

local Preflight = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Datetime = require("@lune/datetime")
local Stdio = require("@lune/stdio")
local Registry = require("./registry")
local Test = require("../libraries/testing/test")
local Report = require("../libraries/testing/preflight-report")
local PreflightChecks = require("../libraries/testing/preflight-checks")
local CheckProviders = require("../libraries/testing/check-providers")
local Inputs = require("../libraries/bootstrap/inputs")

--# Types

type Check = PreflightChecks.Check

--# Constants

local ROOT = "build/debug/preflight"
local RESULT = ROOT .. "/results.json"

--# Helpers

local function validation(check: Registry.Check, reports: { Test.Report }): Check
	return {
		id = check.id,
		path = check.path,
		kind = check.kind,
		cases = check.cases,
		Run = function(selected: string?): Report.Result
			table.clear(reports)
			local previousRef = Inputs.ref
			Inputs.ref = ""
			local ok, message = pcall(check.Run, selected)
			Inputs.ref = previousRef
			local findings: { Report.Finding } = {}
			for _, suite in reports do
				for _, case in suite.Results do
					if not case.Success then
						table.insert(
							findings,
							{ severity = "error", message = case.Error or "test failed", case_name = case.Name, file = check.path, line = 1 }
						)
					end
				end
			end
			if not ok and #findings == 0 then
				for _, finding in Report.FailureFindings(tostring(message), check.path) do
					table.insert(findings, finding)
				end
			end
			return {
				check_id = check.id,
				kind = check.kind,
				status = if ok then "passed" else "failed",
				case_name = selected,
				findings = findings,
			}
		end,
	}
end

--# Functions

function Preflight.Checks(): { Check }
	local reports: { Test.Report } = {}
	local groups = Registry.Groups(function(report)
		table.insert(reports, report)
	end, true)
	local checks: { Check } = {}
	local function collect(check: Registry.Check)
		if check.children then
			for _, child in check.children do
				collect(child)
			end
		else
			table.insert(checks, validation(check, reports))
		end
	end
	for _, group in groups do
		for _, check in group.checks do
			collect(check)
		end
	end
	for _, check in CheckProviders.Load() do
		table.insert(checks, check)
	end
	return PreflightChecks.Read(checks)
end

function Preflight.Run(arguments: { string }?)
	local args = table.clone(arguments or {})
	local problems = args[#args] == "--problems"
	if problems then
		table.remove(args)
	end
	if args[1] == "results" then
		assert(#args == 1, "results takes no arguments")
		assert(Fs.isFile(RESULT), "no previous preflight report")
		Stdio.write(Report.Encode(Report.Read(Serde.decode("json", Fs.readFile(RESULT)))))
		return
	end
	local checks = Preflight.Checks()
	if args[1] == "list" then
		assert(#args == 1, "list takes no arguments")
		local descriptions = {}
		for _, check in checks do
			table.insert(descriptions, { id = check.id, path = check.path, kind = check.kind, cases = check.cases })
		end
		Stdio.write(Serde.encode("json", descriptions, true) .. "\n")
		return
	end
	assert(args[1] == "run" and args[2], "expected preflight list | run <ID|--all|--static> [--case <name>] | results")
	assert(#args == 2 or (#args == 4 and args[3] == "--case"), "unexpected preflight arguments")
	local selected: { Check }
	if args[2] == "--static" then
		assert(#args == 2, "--static does not accept a test case")
		selected = {}
		for _, check in checks do
			if check.kind == "static" then
				table.insert(selected, check)
			end
		end
		assert(#selected > 0, "no static preflight checks were discovered")
	else
		selected = PreflightChecks.Select(checks, args[2], args[4])
	end
	Fs.writeDir(ROOT)
	local candidate = ROOT .. "/lock-" .. Serde.hash("sha256", Datetime.now():toIsoDate() .. tostring(math.random()))
	Fs.writeFile(candidate, "preflight run in progress; remove run.lock only after its process has stopped")
	local locked = pcall(Fs.move, candidate, ROOT .. "/run.lock", false)
	if Fs.isFile(candidate) then
		Fs.removeFile(candidate)
	end
	assert(locked, "another preflight run owns build/debug/preflight/run.lock")
	local ok, message = pcall(function()
		local results: { Report.Result } = {}
		local passed = true
		for _, check in selected do
			local result = PreflightChecks.Execute(check, args[4])
			passed = passed and result.status == "passed"
			table.insert(results, result)
		end
		local report = Report.Read({
			origin = "local-preflight",
			scope = "saved-files",
			observed_at = Datetime.now():toIsoDate(),
			executor = { os = Process.os, arch = Process.arch },
			results = results,
		})
		local bytes = Report.Encode(report)
		if problems then
			for _, result in results do
				for _, finding in result.findings do
					if finding.file and finding.line then
						local location = finding.file .. ":" .. tostring(finding.line)
						if finding.column then
							location ..= ":" .. tostring(finding.column)
						end
						local severity = if finding.severity == "information" then "info" else finding.severity
						Stdio.write(
							location .. ": " .. severity .. ": " .. finding.message:gsub("[\r\n]+", " ") .. "\n"
						)
						if Process.env.GITHUB_ACTIONS == "true" and finding.severity == "error" then
							local escaped = finding.message:gsub("%%", "%%25"):gsub("\r", "%%0D"):gsub("\n", "%%0A")
							Stdio.write("::error file=" .. finding.file .. ",line=" .. tostring(finding.line) .. "::" .. escaped .. "\n")
						end
					end
				end
			end
		end
		Fs.writeFile(RESULT .. ".tmp", bytes)
		Fs.move(RESULT .. ".tmp", RESULT, true)
		Stdio.write(bytes)
		return passed
	end)
	Fs.removeFile(ROOT .. "/run.lock")
	assert(ok, tostring(message))
	if not message then
		Process.exit(1)
	end
end

return Preflight
