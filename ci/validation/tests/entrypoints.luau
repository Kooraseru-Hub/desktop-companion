-- ci/validation/tests/entrypoints.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local Cases = require("../../../libraries/testing/cases")
local Workflows = require("../workflows")
local Catalogue = require("@registry/workflows")

--# Types

type Input = { kind: string, changes: Cases.Patch }

--# Helpers

local function evaluate(input: Input): boolean
	local catalogue = Catalogue.Read()
	local pr = catalogue.pr.value
	local source = catalogue.source.value
	local manual = catalogue.manual.value
	if input.kind == "pr" then
		local candidate = Cases.Apply(pr, input.changes)
		return (pcall(function()
			Workflows.CheckPRBoundaries(candidate, catalogue)
		end))
	elseif input.kind == "source" then
		local candidate = Cases.Apply(source, input.changes)
		return (pcall(function()
			Workflows.CheckEntrypoints(candidate, manual, catalogue)
		end))
	elseif input.kind == "manual" then
		local candidate = Cases.Apply(manual, input.changes)
		return (pcall(function()
			Workflows.CheckEntrypoints(source, candidate, catalogue)
		end))
	elseif input.kind == "receipt" or input.kind == "receipt-stale" then
		return (pcall(Catalogue.DispatchPath, if input.kind == "receipt-stale" then catalogue.pr else catalogue.manual))
	end
	error("unknown workflow boundary case")
end

--# Declaration

local definition: Test.Definition<Input, boolean> = {
	Registration = { Id = "validation.entrypoints.tests", Group = "Workflow rules", Kind = "test" },
	Name = "Event-specific workflow boundaries",
	Execute = evaluate,
	Cases = {
		{ Name = "PR required checks and receipt boundary", Input = { kind = "pr", changes = {} }, Expected = true },
		{ Name = "Source and manual entrypoints", Input = { kind = "source", changes = {} }, Expected = true },
		{
			Name = "Admin receipts dispatch the manual workflow",
			Input = { kind = "receipt", changes = {} },
			Expected = true,
		},
		{
			Name = "Admin receipts cannot dispatch the PR gate",
			Input = { kind = "receipt-stale", changes = {} },
			Expected = false,
		},
		{
			Name = "PR gate cannot omit compatibility",
			Input = { kind = "pr", changes = { patch = { ["jobs.gate.needs"] = { "preflight", "validate" } } } },
			Expected = false,
		},
		{
			Name = "PR gate cannot omit accepted receipts",
			Input = { kind = "pr", changes = { patch = { ["jobs.gate.steps"] = {} } } },
			Expected = false,
		},
		{
			Name = "Untrusted checks cannot request write permissions",
			Input = { kind = "pr", changes = { patch = { ["jobs.preflight.permissions"] = { contents = "write" } } } },
			Expected = false,
		},
		{
			Name = "Source must delegate to shared pipeline",
			Input = {
				kind = "source",
				changes = { patch = { ["jobs.pipeline.uses"] = "./.github/workflows/not-a-pipeline.yml" } },
			},
			Expected = false,
		},
		{
			Name = "Manual dispatch must delegate to shared pipeline",
			Input = { kind = "manual", changes = { remove = { "jobs.pipeline" } } },
			Expected = false,
		},
	},
}

return Test.new(definition)
