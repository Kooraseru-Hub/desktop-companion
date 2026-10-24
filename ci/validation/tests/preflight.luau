-- ci/validation/tests/preflight.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local Report = require("../../../libraries/testing/preflight-report")
local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Hosts = require("@registry/hosts")
local Inputs = require("../../../libraries/bootstrap/inputs")
local PreflightChecks = require("../../../libraries/testing/preflight-checks")

--# Helpers

local function execute(kind: string): boolean
	if kind == "selection" then
		local ran = {}
		local suite = Test.new({
			Name = "Selective",
			Execute = function(value: string): string
				table.insert(ran, value)
				return value
			end,
			Cases = {
				{ Name = "First", Input = "first", Expected = "first" },
				{ Name = "Second", Input = "second", Expected = "second" },
			},
		})
		local report = suite:Report("Second")
		assert(report.Success and #report.Results == 1 and report.Results[1].Name == "Second")
		assert(#ran == 1 and ran[1] == "second")
		assert(not pcall(suite.Report, suite, "Missing") and #ran == 1)
		assert(suite:Report().Success and #ran == 3)
	elseif kind == "registry" then
		local checks: { PreflightChecks.Check } = {
			{
				id = "example",
				path = "example.luau",
				kind = "test",
				cases = { "First" },
				Run = function()
					error("selection must not execute a check")
				end,
			},
		}
		local selected = PreflightChecks.Select(checks, "example", "First")
		assert(#selected == 1 and selected[1].id == "example")
		assert(not pcall(PreflightChecks.Select, checks, "missing", nil))
		assert(not pcall(PreflightChecks.Select, checks, "example", "missing"))
		assert(not pcall(PreflightChecks.Select, checks, "--all", "First"))
	elseif kind == "shape" then
		local value = {
			origin = "local-preflight",
			scope = "saved-files",
			observed_at = "2026-10-22T00:00:00Z",
			executor = { os = "example-os", arch = "example-arch" },
			results = {
				{
					check_id = "example",
					kind = "test",
					status = "failed",
					findings = { { severity = "error", message = "assertion failed" } },
				},
			},
		}
		assert(Report.Read(value).results[1].status == "failed")
		local unsupported = Serde.decode("json", Serde.encode("json", value)) :: { [string]: unknown }
		unsupported.schema_version = 1
		assert(not pcall(Report.Read, unsupported))
		local invalid = Report.Read(value)
		invalid.results[1].status = "invented"
		assert(not pcall(Report.Read, invalid))
		invalid.results[1].status = "passed"
		invalid.results[1].findings[1].line = 0
		assert(not pcall(Report.Read, invalid))
		local empty = Report.Read(value)
		empty.results[1].findings = {}
		assert(Report.Encode(empty):find('"findings":[]', 1, true) ~= nil)

	elseif kind == "contracts" then
		local check: PreflightChecks.Check = {
			id = "example",
			path = "example.luau",
			kind = "test",
			Run = function()
				return { check_id = "wrong", kind = "test", status = "passed", findings = {} }
			end,
		}
		assert(PreflightChecks.Execute(check, nil).status == "error")
		check.Run = function(_selected: string?): Report.Result
			error("tool crashed")
		end
		assert(PreflightChecks.Execute(check, nil).status == "error")
		assert(not pcall(PreflightChecks.Read, { check, check }))
		assert(not pcall(PreflightChecks.Read, { { id = "missing-run", path = "example.luau", kind = "test" } }))
		check.Run = function(selected: string?): Report.Result
			return { check_id = "example", kind = "test", status = "passed", case_name = selected, findings = {} }
		end
		assert(PreflightChecks.Execute(check, "one").status == "passed")
		check.kind = "compiler"
		check.diagnostics = {
			watch = { "**/*.example" },
			tools = { { extension = "Example.future", path = "bin/tool", environment = "EXAMPLE_TOOL" } },
		}
		local registration = PreflightChecks.Read({ check })[1]
		assert(registration.diagnostics and registration.diagnostics.watch[1] == "**/*.example")
		assert(registration.diagnostics.tools and registration.diagnostics.tools[1].environment == "EXAMPLE_TOOL")
		check.kind = "test"
		assert(not pcall(PreflightChecks.Read, { check }), "automatic diagnostics accepted runtime tests")

	elseif kind == "host-entry" then
		local root = "build/temp/tests/host-entry"
		Fs.writeDir(root)
		Fs.writeFile(
			root .. "/valid.luau",
			[[
local Host = {}
function Host.Run(target, development)
    assert(target.name == "renamed-target" and target.configuration.token == "forwarded" and development == false)
end
function Host.Checks(target)
    return { { id = "custom.check", path = "custom.luau", kind = "test", Run = function()
        assert(target.name == "renamed-target")
        return { check_id = "custom.check", kind = "test", status = "passed", findings = {} }
    end } }
end
return Host
]]
		)
		Fs.writeFile(root .. "/invalid.luau", "return { Run = function() end }\n")
		local ok, message = pcall(function()
			local host = Hosts.Load(root .. "/valid")
			local target: Hosts.Target = {
				name = "renamed-target",
				host = "custom",
				architecture = "custom-arch",
				configuration = { token = "forwarded" },
			}
			host.Run(target, false)
			local checks = PreflightChecks.Read(host.Checks(target))
			assert(PreflightChecks.Execute(checks[1], nil).status == "passed")
			assert(not pcall(Hosts.Load, root .. "/invalid"))
		end)
		Fs.removeFile(root .. "/valid.luau")
		Fs.removeFile(root .. "/invalid.luau")
		assert(ok, tostring(message))

	elseif kind == "inventory" then
		local root = "build/temp/tests/host-inventory"
		Fs.writeDir(root)
		Fs.writeFile(root .. "/saved.txt", "untracked input")
		local previous = Inputs.ref
		local ok, message = pcall(function()
			Inputs.ref = ""
			assert(#Inputs.Files(root) == 1 and Inputs.Read(root .. "/saved.txt") == "untracked input")
			Inputs.ref = "HEAD"
			assert(#Inputs.Files(root) == 0, "revision inventory included untracked worktree files")
			assert(table.find(Inputs.Files("ci"), "ci/main.luau"), "revision inventory lost tracked inputs")
			Inputs.ref = ""
			Fs.removeFile(root .. "/saved.txt")
			assert(#Inputs.Files(root) == 0, "deleted input survived discovery")
		end)
		Inputs.ref = previous
		if Fs.isFile(root .. "/saved.txt") then
			Fs.removeFile(root .. "/saved.txt")
		end
		assert(ok, tostring(message))

	elseif kind == "diagnostics" then
		local findings = Report.FailureFindings(
			"/runner/ci/validation/policy:313: ci/integration/github/client.luau: missing public function: Run\n"
				.. "ci/integration/github/labels.luau: logging belongs to the caller: print",
			"ci/validation/policy.luau"
		)
		assert(#findings == 2, "all policy violations must be independently addressable")
		assert(findings[1].file == "ci/integration/github/client.luau" and findings[1].line == 1)
		assert(findings[2].file == "ci/integration/github/labels.luau")
		local fallback = Report.FailureFindings("unstructured failure", "ci/validation/workflows.luau")
		assert(#fallback == 1 and fallback[1].file == "ci/validation/workflows.luau")
		assert(fallback[1].line == 1 and fallback[1].severity == "error")

	elseif kind == "hosts" then
		local files = {
			"hosts/example/build.luau",
			"hosts/example/runtime/mod.rs",
			"hosts/example/targets/custom_arch/build.toml",
		}
		local function read(_path: string): string
			return 'runner = "example-runner"\n'
		end
		local hosts, matrix = Hosts.Discover(files, read)
		local selected, target = Hosts.Resolve(hosts, matrix, "native", "example", "custom_arch")
		assert(selected.entry == "hosts/example/build" and target.name == "example-custom_arch")
		assert(target.configuration.runner == "example-runner")
		assert(not pcall(Hosts.Resolve, hosts, matrix, "missing", "example", "custom_arch"))
		assert(not pcall(Hosts.Resolve, hosts, matrix, "native", "other", "custom_arch"))
		assert(not pcall(Hosts.Resolve, hosts, { matrix[1], matrix[1] }, "native", "example", "custom_arch"))
		assert(not pcall(Hosts.Discover, { files[3] }, read))
		assert(not pcall(Hosts.Discover, { files[1], files[3] }, read))
		assert(not pcall(Hosts.Discover, files, function()
			return 'name = "manual-name"'
		end))
		assert(not pcall(Hosts.Discover, { "hosts/../build.luau" }, read))
		-- Adding another architecture requires no registration change.
		table.insert(files, "hosts/example/targets/another_arch/build.toml")
		local expanded, targets = Hosts.Discover(files, read)
		assert(#targets == 2)
		assert(
			select(2, Hosts.Resolve(expanded, targets, "native", "example", "another_arch")).name
				== "example-another_arch"
		)
		table.remove(files)
		assert(#select(2, Hosts.Discover(files, read)) == 1)

		table.insert(files, "hosts/another/build.luau")
		table.insert(files, "hosts/another/runtime/mod.rs")
		table.insert(files, "hosts/another/targets/custom_arch/build.toml")
		local additional, allTargets = Hosts.Discover(files, read)
		assert(#allTargets == 2)
		assert(Hosts.Resolve(additional, allTargets, "native", "another", "custom_arch").entry == "hosts/another/build")

	else
		error("unknown preflight fixture")
	end
	return true
end

--# Declaration

return Test.new({
	Registration = { Id = "validation.preflight.tests", Group = "Configuration", Kind = "test" },
	Name = "Selective local validation",
	Execute = execute,
	Cases = {
		{ Name = "Keep saved-file and selected-revision inventories isolated", Input = "inventory", Expected = true },
		{ Name = "Load host entries through the shared callable shape", Input = "host-entry", Expected = true },
		{ Name = "Enforce provider and result contracts", Input = "contracts", Expected = true },
		{
			Name = "Discover host and architecture additions and removals from folders",
			Input = "hosts",
			Expected = true,
		},
		{
			Name = "Select exactly one case and reject unknown cases before execution",
			Input = "selection",
			Expected = true,
		},
		{ Name = "Reject unknown checks and cases before execution", Input = "registry", Expected = true },
		{ Name = "Validate report shapes without numeric versions", Input = "shape", Expected = true },
		{ Name = "Resolve policy failures to individual source files", Input = "diagnostics", Expected = true },
	},
})
