-- ci/libraries/testing/preflight-checks.luau
--!strict

local PreflightChecks = {}

--# Modules

local Report = require("./preflight-report")
local Test = require("./test")
local Shape = require("../registry/shape")

--# Types

export type Check = {
	id: string,
	path: string,
	kind: string,
	cases: { string }?,
	Run: (string?) -> Report.Result,
}

--# Functions

-- Validate module registrations before discovery exposes them to callers.
function PreflightChecks.Read(value: unknown): { Check }
	local checks: { Check } = {}
	local seen: { [string]: boolean } = {}
	for _, raw in Shape.Sequence(value) do
		local item = Shape.Object(raw, { "id", "path", "kind", "cases", "Run" })
		local id = Shape.Text(item.id, "check ID")
		assert(not seen[id], "duplicate check ID: " .. id)
		seen[id] = true
		local kind = Shape.Text(item.kind, "check kind")
		assert(table.find({ "static", "compiler", "test" }, kind), "unsupported check kind")
		assert(type(item.Run) == "function", "check requires Run")
		table.insert(checks, {
			id = id,
			path = Shape.Relative(item.path),
			kind = kind,
			cases = if item.cases == nil then nil else Shape.Strings(item.cases, "test case"),
			Run = item.Run :: (string?) -> Report.Result,
		})
	end
	return checks
end

-- Providers must return their registered identity, case, kind and a supported result shape.
function PreflightChecks.Execute(check: Check, selected: string?): Report.Result
	local ok, result = pcall(function()
		local value = Report.Result(check.Run(selected))
		assert(value.check_id == check.id and value.kind == check.kind, "check returned a mismatched identity or kind")
		assert(value.case_name == selected, "check returned a mismatched case selection")
		return value
	end)
	if ok then
		return result
	end
	return {
		check_id = check.id,
		kind = check.kind,
		case_name = selected,
		status = "error",
		findings = { { severity = "error", message = tostring(result) } },
	}
end

-- Validate the entire selection before running anything, including case names.
function PreflightChecks.Select(checks: { Check }, id: string, selected: string?): { Check }
	local result: { Check } = {}
	for _, check in checks do
		if id == "--all" or id == check.id then
			table.insert(result, check)
		end
	end
	assert(#result > 0, "unknown check ID: " .. id)
	if selected then
		assert(id ~= "--all", "--case requires one check ID")
		local cases = result[1].cases
		assert(cases and table.find(cases, selected), "unknown case for " .. id .. ": " .. selected)
	end
	return result
end

function PreflightChecks.Suite<Input, Output>(id: string, path: string, suite: Test.Suite<Input, Output>): Check
	local cases = {}
	for _, case in suite.Cases do
		table.insert(cases, case.Name)
	end
	return {
		id = id,
		path = path,
		kind = "test",
		cases = cases,
		Run = function(selected): Report.Result
			local report = suite:Report(selected)
			local findings: { Report.Finding } = {}
			for _, case in report.Results do
				if not case.Success then
					table.insert(
						findings,
						{ severity = "error", message = case.Error or "test failed", case_name = case.Name }
					)
				end
			end
			return {
				check_id = id,
				kind = "test",
				status = if report.Success then "passed" else "failed",
				case_name = selected,
				findings = findings,
			}
		end,
	}
end

return PreflightChecks
