-- source/build.luau
--!strict

local Build = {}

--# Modules

local Process = require("@lune/process")
local Hosts = require("../ci/libraries/registry/hosts")
local PreflightChecks = require("../ci/libraries/testing/preflight-checks")
local ResourceTests = require("./packaging/tests/resources")

--# Helpers

local function resolve(target: string): (Hosts.Module, Hosts.Target)
	local hosts, matrix = Hosts.Read()
	local architecture = Process.arch
	if target == "native" then
		for _, hostDeclaration in hosts do
			if hostDeclaration.os == Process.os then
				local entry = Hosts.Load(hostDeclaration.entry)
				if entry.Architecture then
					architecture = entry.Architecture()
				end
			end
		end
	end
	local host, specification = Hosts.Resolve(hosts, matrix, target, Process.os, architecture)
	return Hosts.Load(host.entry), specification
end

--# Functions

function Build.Checks(): { PreflightChecks.Check }
	local host, target = resolve("native")
	local checks = host.Checks(target)
	table.insert(
		checks,
		PreflightChecks.Suite("validation.resources.tests", "source/packaging/tests/resources.luau", ResourceTests)
	)
	for _, check in checks do
		local run = check.Run
		check.Run = function(selected)
			local result = run(selected)
			result.target = target.name
			return result
		end
	end
	return checks
end

-- CI owns invocation and evidence. Discovered target paths select an entry implementing the host shape.
function Build.Run(arguments: { string }?)
	assert(Process.env.GITHUB_ACTIONS == "true", "Use GitHub Local Actions for application integration builds")
	local target = assert(Process.env.CI_BUILD_TARGET, "workflow did not select a build target")
	local development = Process.env.CI_BUILD_PROFILE == "development"
	assert(not development or Process.env.ACT == "true", "development profile is local-only")
	assert(
		target ~= "native" or development or (arguments and arguments[1] == "--toolchain"),
		"native builds require a local development run"
	)
	local host, specification = resolve(target)
	if arguments and #arguments > 0 then
		assert(#arguments == 1 and arguments[1] == "--toolchain", "unexpected project build arguments")
		local prepare = assert(host.Toolchain, "selected host does not expose toolchain preparation")
		prepare(specification)
		return
	end
	ResourceTests:Run()
	host.Run(specification, development)
end

return Build
