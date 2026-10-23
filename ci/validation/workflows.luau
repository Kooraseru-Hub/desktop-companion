-- ci/validation/workflows.luau
--!strict

local Workflows = {}

--# Modules

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Rules = require("../libraries/registry/rules")

--# Types

type ControlCheck = {
	source: string,
	section: string?,
	path: string,
	default_type: string,
}

--# Helpers

local function readYaml(path: string): unknown
	local source = Fs.readFile(path)

	return Serde.decode("yaml", source)
end

local function validateControls(workflow: unknown, check: ControlCheck)
	local source = Fs.readFile(check.source)
	local document = Serde.decode("json", source)
	local controls = Rules.Entries(if check.section then Rules.Property(document, check.section) else document)
	local inputs = Rules.Entries(Rules.Property(workflow, check.path))
	local expectedCount = 0

	for key, rawDefinition in pairs(controls) do
		assert(type(key) == "string", "expected control name")

		local definition = Rules.Entries(rawDefinition)
		local rawInput = inputs[key]
		assert(rawInput ~= nil, "missing CI control: " .. key)

		local input = Rules.Entries(rawInput)
		local expectedType = definition.type or check.default_type

		assert(input.type == expectedType, "incorrect CI control type: " .. key)
		assert(input.default == definition.default, "incorrect CI control default: " .. key)

		if definition.options ~= nil then
			local choices = Rules.Array(definition.options)
			local offeredChoices = Rules.Array(input.options)

			for _, choice in ipairs(choices) do
				assert(type(choice) == "string", "expected control choice")
				assert(table.find(offeredChoices, choice), "missing CI choice: " .. key .. " / " .. choice)
			end
		end

		expectedCount += 1
	end

	local actualCount = 0

	for _ in pairs(inputs) do
		actualCount += 1
	end

	assert(actualCount == expectedCount, "workflow inputs differ from the control catalogue")
end

--# Functions

function Workflows.CheckBoundaries(workflow: unknown)
	local jobs = Rules.Entries(Rules.Property(workflow, "jobs"))
	local gate = Rules.Entries(jobs.gate)
	assert(gate.name == nil, "gate must retain its required status identity")
	assert(tostring(gate["if"]):find("always()", 1, true), "gate must evaluate failed dependencies")

	for _, name in { "validate", "build", "repository", "pages", "release", "images", "validation-receipt" } do
		assert(table.find(Rules.Array(gate.needs), name), "gate must observe stage: " .. name)
	end

	for _, name in { "validate", "build", "release", "gate", "publish-repository", "publish-pages", "publish-release" } do
		assert(jobs[name] ~= nil, "missing workflow stage: " .. name)
	end

	for _, name in { "images", "build", "repository", "pages", "release" } do
		local permissions = Rules.Entries(Rules.Entries(jobs[name]).permissions or {})

		for _, permission in permissions do
			assert(permission ~= "write", "generation stage requests write permission: " .. name)
		end
	end

	for _, name in { "publish-repository", "publish-pages", "publish-release" } do
		local job = Rules.Entries(jobs[name])
		assert(table.find(Rules.Array(job.needs), "gate"), "publication must depend on gate: " .. name)
		local condition = tostring(job["if"])

		for _, required in
			{
				"needs.gate.result == 'success'",
				"needs.validate.outputs.local_execution == 'false'",
				"github.ref == 'refs/heads/source'",
			}
		do
			assert(condition:find(required, 1, true), "missing publication boundary: " .. name .. " / " .. required)
		end
	end
end

function Workflows.CheckActions(workflow: unknown, actionRules: Rules.Document, load: ((string) -> unknown)?)
	local visited: { [string]: boolean } = {}
	local active: { [string]: boolean } = {}
	local readAction = load or readYaml

	local function inspect(document: unknown)
		local function visitSteps(steps: unknown)
			if steps == nil then
				-- Reusable workflow jobs have 'uses' instead of a steps array.
				return
			end
			for _, rawStep in Rules.Array(steps) do
				local step = Rules.Entries(rawStep)
				local reference = step.uses

				if type(reference) == "string" and reference:sub(1, 2) == "./" then
					assert(not reference:find("..", 3, true), "local action must remain inside repository")
					local path = reference .. "/action.yml"
					assert(not active[path], "cyclic local action reference: " .. reference)

					if not visited[path] then
						active[path] = true
						local action = readAction(path)
						Rules.Validate(action, actionRules)
						inspect(action)
						active[path] = nil
						visited[path] = true
					end
				end
			end
		end

		local fields = Rules.Entries(document)

		if fields.jobs ~= nil then
			for _, job in Rules.Entries(fields.jobs) do
				visitSteps(Rules.Entries(job).steps)
			end
		else
			visitSteps(Rules.Property(document, "runs.steps"))
		end
	end

	inspect(workflow)
end


-- A PR never receives build/publication permissions from its proposed changes.
-- The stable gate observes every required independent check and verifies receipts.
function Workflows.CheckPRBoundaries(workflow: unknown)
	local jobs = Rules.Entries(Rules.Property(workflow, "jobs"))
	local gate = Rules.Entries(jobs.gate)
	local needs = Rules.Array(gate.needs)
	assert(gate.name == nil and tostring(gate["if"]):find("always()", 1, true),
		"PR required gate must preserve its identity and run after failures")
	for _, name in { "preflight", "native-compat", "validate" } do
		assert(jobs[name] ~= nil and table.find(needs, name), "PR gate must observe " .. name)
	end
	local uses = Rules.Array(gate.steps)
	local receipt = false
	for _, raw in uses do
		local step = Rules.Entries(raw)
		if type(step.run) == "string" and step.run:find("receipts verify-pr", 1, true) then
			receipt = true
		end
	end
	assert(receipt, "PR gate must verify independently accepted build evidence")
	for _, name in { "preflight", "native-compat" } do
		local job = Rules.Entries(jobs[name])
		if name == "preflight" then
			assert(job.uses == "./.github/workflows/verification.yml",
				"PR preflight must use independent check workflow")
		end
		local permissions = Rules.Entries(job.permissions)
		for _, level in permissions do
			assert(level ~= "write", "untrusted PR checks cannot receive write permissions")
		end
	end
end

-- Administrator receipt requests must target the workflow owning manual
-- dispatch, not the PR acceptance workflow. Derive the expected basename from
-- the manual workflow path to avoid a second operation inventory.
function Workflows.CheckReceiptDispatch(source: string, manualPath: string)
	local filename = assert(manualPath:match("([^/]+)$"), "invalid manual workflow path")
	local route = '"/actions/workflows/' .. filename .. '/dispatches"'
	assert(source:find(route, 1, true), "administrator receipt request must dispatch " .. filename)
end

-- Entrypoints select *why* CI runs; the reusable pipeline owns its trusted stages.
function Workflows.CheckEntrypoints(source: unknown, manual: unknown)
	for _, pair in {
		{ source, "on.push", "source" },
		{ manual, "on.workflow_dispatch", "manual" },
	} do
		local workflow, trigger, kind = pair[1], pair[2], pair[3]
		assert(Rules.Property(workflow, trigger) ~= nil, "missing " .. kind .. " entrypoint trigger")
		local jobs = Rules.Entries(Rules.Property(workflow, "jobs"))
		local call = Rules.Entries(jobs.pipeline)
		assert(call.uses == "./.github/workflows/pipeline.yml", "entrypoint must call trusted pipeline")
	end
end

function Workflows.Run()
	local definitions = Rules.Read("ci/validation/ruleset.json", "workflows.rules")
	local workflow = readYaml(".github/workflows/pipeline.yml")
	local manual = readYaml(".github/workflows/build.yml")
	local pullRequest = readYaml(".github/workflows/ci.yml")
	local verification = readYaml(".github/workflows/verification.yml")
	local source = readYaml(".github/workflows/source.yml")
	local controlCheck = definitions.controls
	local actionRules = definitions.actions

	assert(controlCheck ~= nil, "missing control validation definition")
	assert(actionRules ~= nil, "missing action validation rules")

	Rules.Validate(workflow, definitions)
	Workflows.CheckBoundaries(workflow)
	Workflows.CheckActions(workflow, actionRules)
	validateControls(manual, controlCheck)
	Workflows.CheckPRBoundaries(pullRequest)
	Workflows.CheckEntrypoints(source, manual)
	Workflows.CheckReceiptDispatch(Fs.readFile("ci/security/receipts/cli.luau"), ".github/workflows/build.yml")
	Workflows.CheckActions(pullRequest, actionRules)
	Workflows.CheckActions(verification, actionRules)

	for _, name in ipairs(Fs.readDir(".github/actions")) do
		local path = ".github/actions/" .. name .. "/action.yml"

		if Fs.isFile(path) then
			local action = readYaml(path)

			Rules.Validate(action, actionRules)
		end
	end
end

return Workflows
