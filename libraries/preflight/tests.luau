--!strict

-- Standalone library verification, deliberately not registered with production CI.
local Tests = {}

local Test = require("../testing/test")
local Arbor = require("@arbor")
local Preflight = require("@preflight")

local function evaluate(kind: string): boolean
	local rules: { Arbor.Rule<number> } = {
		{
			id = "positive",
			message = "must be positive",
			Accept = function(value)
				return value > 0
			end,
		},
		{
			id = "even",
			message = "must be even",
			Accept = function(value)
				return value % 2 == 0
			end,
		},
	}
	if kind == "shared" then
		for _, input in { -1, 2 } do
			local direct = Arbor.Evaluate(input, rules)
			local result = Preflight.Run({ Preflight.FromRules("number", input, rules) }).results[1]
			assert(#result.cases == 2 and #result.findings == #direct.findings)
			assert(result.status == (if input == 2 then "passed" else "failed"))
			assert(pcall(function()
				Arbor.Require(input, rules)
			end) == (input == 2))
		end
		return true
	elseif kind == "crash" then
		local calls = 0
		local crashRules: { Arbor.Rule<number> } = {
			{
				id = "crash",
				message = "unused",
				Accept = function(_value: number): boolean
					error("reader crashed")
				end,
			},
			{
				id = "next",
				message = "second failure",
				Accept = function(_value: number): boolean
					calls += 1
					return false
				end,
			},
		}
		local result = Arbor.Evaluate(1, crashRules)
		assert(calls == 1 and #result.findings == 2)
		assert(result.cases[1].status == "error" and result.cases[2].status == "failed")
		return true
	elseif kind == "ids" then
		local duplicate = { rules[1], rules[1] }
		assert(Arbor.Evaluate(2, duplicate).cases[2].status == "error")
		local check = Preflight.FromRules("number", 2, rules)
		local result = Preflight.Run({ check, check })
		assert(result.results[1].status == "passed" and result.results[2].status == "error")
		return true
	elseif kind == "check-crash" then
		local report = Preflight.Run({
			{
				id = "broken",
				Evaluate = function(): Arbor.Evaluation
					error("evaluation crashed")
				end,
			},
			Preflight.FromRules("healthy", 2, rules),
		})
		assert(report.results[1].status == "error" and report.results[2].status == "passed")
		return true
	elseif kind == "parse" then
		local schema = {
			label = function(value: unknown): string
				assert(type(value) == "string", "expected string")
				return value
			end,
			enabled = function(value: unknown): boolean
				assert(type(value) == "boolean", "expected boolean")
				return value
			end,
			parent = function(value: unknown): string?
				assert(value == nil or type(value) == "string", "expected optional string")
				return value
			end,
		}
		local good = Arbor.Parse({ label = "child", enabled = true }, schema)
		local value = assert(good.value)
		-- These assignments verify projection inference under the real analyzer.
		local label: string = value.label
		local enabled: boolean = value.enabled
		local parent: string? = value.parent
		assert(label == "child" and enabled and parent == nil and #good.findings == 0)
		local bad = Arbor.Parse({ label = 42, enabled = "yes", extra = true }, schema)
		assert(bad.value == nil and #bad.findings == 3)
		local missing = Arbor.Parse({}, schema)
		assert(missing.value == nil and #missing.findings == 2)
		local scalar = Arbor.Parse(false, schema)
		assert(scalar.value == nil and #scalar.findings == 1)
		return true
	end
	error(`unknown library fixture: {kind}`)
end

function Tests.Run()
	Test.new({
		Name = "Independent Arbor and preflight library contracts",
		Execute = evaluate,
		Cases = {
			{ Name = "Runtime and preflight consume the same contracts", Input = "shared", Expected = true },
			{ Name = "Predicate crashes do not hide later contract findings", Input = "crash", Expected = true },
			{ Name = "Duplicate contract and check identities are execution errors", Input = "ids", Expected = true },
			{ Name = "Evaluator crashes do not stop independent checks", Input = "check-crash", Expected = true },
			{ Name = "Typed field projections validate before exposing values", Input = "parse", Expected = true },
		},
	}):Run()
end

-- Explicit standalone test entry; production consumers import the library root.
Tests.Run()
return Tests
