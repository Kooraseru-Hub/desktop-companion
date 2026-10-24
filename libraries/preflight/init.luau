--!strict

-- Pure preflight execution over Arbor contracts. Callers own inventory, input
-- snapshots, diagnostics publication, and any runtime enforcement.
local Preflight = {}

local Arbor = require("@arbor")

export type Check = { id: string, Evaluate: () -> Arbor.Evaluation }
export type Result = {
	id: string,
	status: "passed" | "failed" | "error",
	cases: { Arbor.Case },
	findings: { Arbor.Finding },
}
export type Report = { results: { Result } }

-- Bind a snapshot to shared contracts; construction has no execution effects.
function Preflight.FromRules<Input>(id: string, input: Input, rules: { Arbor.Rule<Input> }): Check
	return {
		id = id,
		Evaluate = function(): Arbor.Evaluation
			return Arbor.Evaluate(input, rules)
		end,
	}
end

-- Run independently selected checks. Duplicate IDs and evaluator crashes remain
-- visible execution errors. This report grants no CI or publication authority.
function Preflight.Run(checks: { Check }): Report
	local results: { Result } = {}
	local seen: { [string]: boolean } = {}
	for _, check in checks do
		local evaluation: Arbor.Evaluation
		if check.id == "" or seen[check.id] then
			local finding: Arbor.Finding =
				{ id = check.id, status = "error", message = "missing or duplicate check ID" }
			local findings: { Arbor.Finding } = { finding }
			evaluation = { cases = {}, findings = findings }
		else
			seen[check.id] = true
			local ok, value = pcall(check.Evaluate)
			if ok then
				evaluation = value
			else
				local finding: Arbor.Finding = { id = check.id, status = "error", message = tostring(value) }
				local findings: { Arbor.Finding } = { finding }
				evaluation = { cases = {}, findings = findings }
			end
		end
		local status: "passed" | "failed" | "error" = "passed"
		for _, finding in evaluation.findings do
			if finding.status == "error" then
				status = "error"
				break
			end
			status = "failed"
		end
		local result: Result = {
			id = check.id,
			status = status,
			cases = evaluation.cases,
			findings = evaluation.findings,
		}
		table.insert(results, result)
	end
	return { results = results }
end

-- Enforcement is the executable boundary: failed contracts never authorize work.
function Preflight.Require(checks: { Check }): Report
    local report = Preflight.Run(checks)
    local messages = {}
    for _, result in report.results do
        for _, finding in result.findings do
            table.insert(messages, `{result.id}/{finding.id}: {finding.message}`)
        end
    end
    if #messages > 0 then error(table.concat(messages, "\n"), 2) end
    return report
end

return Preflight
