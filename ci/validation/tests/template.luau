-- ci/validation/tests/template.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Template = require("../template")
local Workflows = require("@registry/workflows")

--# Types

type Input = {
	Remove: string?,
	Replace: { [string]: string }?,
	RemoveRole: string?,
	MalformedRole: string?,
	RemoveWorkflowCommand: string?,
}

--# Helpers

local function execute(input: Input): boolean
	local catalogue = Workflows.Read()
	if input.RemoveWorkflowCommand then
		input = table.clone(input)
		local selected: string? = nil
		for _, document in catalogue.documents do
			if not document.source:find(input.RemoveWorkflowCommand, 1, true) then
				continue
			end
			assert(not selected, "ambiguous advisory workflow fixture")
			selected = document.path
		end
		input.Remove = assert(selected, "missing advisory workflow fixture")
	end
	if input.RemoveRole then
		local role = Workflows.Role(catalogue, input.RemoveRole)
		assert(role, "unknown fixture role")
		input = table.clone(input)
		input.Remove = role.path
	end
	if input.MalformedRole then
		local role = Workflows.Role(catalogue, input.MalformedRole)
		assert(role, "unknown fixture role")
		input = table.clone(input)
		input.Replace = { [role.path] = "jobs: [" }
	end
	local result =
		Process.exec("git", { "ls-files", "--cached", "--others", "--exclude-standard", "--deduplicate", "-z" })
	assert(result.ok, "cannot inventory template fixture")
	local files: { string } = {}
	local seen: { [string]: boolean } = {}
	for path in result.stdout:gmatch("[^%z]+") do
		if
			Fs.isFile(path)
			and (not input.Remove or (path ~= input.Remove and path:sub(1, #input.Remove + 1) ~= input.Remove .. "/"))
		then
			table.insert(files, path)
			seen[path] = true
		end
	end
	for path in input.Replace or {} do
		if not seen[path] then
			table.insert(files, path)
			seen[path] = true
		end
	end
	local findings = Template.Check(function(path)
		assert(seen[path], "missing tracked file: " .. path)
		local replacement = if input.Replace then input.Replace[path] else nil
		return replacement or Fs.readFile(path)
	end, files)
	if
		not input.Remove
		and not input.Replace
		and not input.RemoveRole
		and not input.MalformedRole
		and not input.RemoveWorkflowCommand
		and #findings > 0
	then
		local messages = {}
		for _, finding in findings do
			table.insert(messages, `{finding.Path}: {finding.Message}`)
		end
		error(table.concat(messages, "\n"))
	end
	return #findings == 0
end

--# Declaration

local definition: Test.Definition<Input, boolean> = {
	Registration = { Id = "validation.template.tests", Group = "Configuration", Kind = "test" },
	Name = "Independent upstream template conformance",
	Execute = execute,
	Cases = {
		{ Name = "Current template conforms", Input = {}, Expected = true },
		{
			Name = "Recursive local actions are drift",
			Input = {
				Replace = {
					[".github/actions/setup-lune/action.yml"] = "runs:\n  using: composite\n  steps:\n    - uses: ./.github/actions/setup-lune\n",
				},
			},
			Expected = false,
		},

		{
			Name = "Additional language source is permitted",
			Input = { Replace = { ["source/go/main.go"] = "package main" } },
			Expected = true,
		},
		{
			Name = "Application code must stay under source",
			Input = { Replace = { ["application/main.go"] = "package main" } },
			Expected = false,
		},
		{
			Name = "Native host implementations have their own owner",
			Input = { Replace = { ["hosts/example/native.rs"] = "pub struct Native;" } },
			Expected = true,
		},

		{ Name = "Missing infrastructure is drift", Input = { Remove = "ci/security/receipts" }, Expected = false },
		{
			Name = "Missing CI orchestrator is drift",
			Input = { RemoveRole = "pr" },
			Expected = false,
		},
		{
			Name = "Conformance workflow may be removed",
			Input = { RemoveWorkflowCommand = "template-check" },
			Expected = true,
		},
		{
			Name = "PowerShell CI wrapper is drift",
			Input = { Replace = { ["ci/validate.ps1"] = "Write-Host 'bypass'" } },
			Expected = false,
		},
		{
			Name = "Generated agent instructions must stay ignored",
			Input = { Replace = { [".gitignore"] = "/build/\\n" } },
			Expected = false,
		},
		{
			Name = "Copied downstream rules cannot override upstream rules",
			Input = { Replace = { ["ci/validation/ruleset.json"] = "{}" } },
			Expected = true,
		},
		{
			Name = "Build controls cannot move back to repository config",
			Input = { Replace = { ["config/project.toml"] = "[build]\nrunner = 'ubuntu-latest'\n" } },
			Expected = false,
		},
		{
			Name = "Application may select its own build commands",
			Input = { Replace = { ["source/build.toml"] = "[build]\ncommands = [['my-builder', 'compile']]\n" } },
			Expected = true,
		},
		{
			Name = "Malformed application build shape is drift",
			Input = { Replace = { ["source/build.toml"] = "build = 42\n" } },
			Expected = false,
		},
		{
			Name = "Unignored build output is drift",
			Input = { Replace = { [".gitignore"] = "# No output ignore\n" } },
			Expected = false,
		},
		{
			Name = "Tracked build output is drift",
			Input = { Replace = { ["build/temp/tests/unwanted.txt"] = "output" } },
			Expected = false,
		},
		{
			Name = "Malformed workflow is reported",
			Input = { MalformedRole = "pr" },
			Expected = false,
		},
		{
			Name = "Lua infrastructure must use a returned module",
			Input = {
				Replace = {
					["ci/fabricator/execute.luau"] = "-- ci/fabricator/execute.luau\n--!strict\nlocal value = 1\n",
				},
			},
			Expected = false,
		},
		{
			Name = "Downstream modules are inspected without execution",
			Input = {
				Replace = {
					["ci/fabricator/execute.luau"] = "-- ci/fabricator/execute.luau\n--!strict\n\nlocal Execute = {}\n\nfunction Execute.Run()\n    error('Downstream code must never execute during conformance')\nend\n\nreturn Execute\n",
				},
			},
			Expected = true,
		},
	},
}

return Test.new(definition)
