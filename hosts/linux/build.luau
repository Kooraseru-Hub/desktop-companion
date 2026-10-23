-- hosts/linux/build.luau
--!strict

local Linux = {}

--# Modules

local Process = require("@lune/process")
local Resources = require("../../source/packaging/resources")
local CargoChecks = require("../../source/cargo/checks")
local CargoCheckTests = require("../../source/cargo/tests/checks")
local PreflightChecks = require("../../ci/libraries/testing/preflight-checks")
local Hosts = require("../../ci/libraries/registry/hosts")
local Shape = require("../../ci/libraries/registry/shape")

--# Functions

-- Native preflight uses the installed Linux toolchain; distribution builds still own Docker packaging.
local function check(operation: CargoChecks.Operation): CargoChecks.Execution
	assert(Process.os == "linux", "Linux checks require a native Linux runner")
	return CargoChecks.Execute(operation, { CARGO_BUILD_JOBS = Process.env.CARGO_BUILD_JOBS or "2" }, nil, true)
end

function Linux.Architecture(): string
	return CargoChecks.Architecture()
end

function Linux.Checks(_target: Hosts.Target)
	local checks = CargoChecks.Checks(check)
	table.insert(
		checks,
		PreflightChecks.Suite("rust.provider.tests", "source/cargo/tests/checks.luau", CargoCheckTests)
	)
	return checks
end

function Linux.Run(target: Hosts.Target, _development: boolean?)

	local platform = Shape.Text(target.configuration.platform, "container platform")
	local docker = Process.exec("docker", { "info", "--format", "{{.OSType}}" })
	assert(docker.ok and docker.stdout:match("^linux%s*$"), "Linux packaging requires a Linux Docker engine")
	local buildx = Process.exec("docker", { "buildx", "version" })
	assert(buildx.ok, "Buildx is required to honor the Dockerfile-specific context exclusions")
	local result = Process.exec("docker", {
		"buildx",
		"build",
		"--platform",
		platform,
		"--progress=plain",
		"--file",
		"hosts/linux/Dockerfile",
		"--output",
		"type=local,dest=build/results/builds/local",
		".",
	}, { stdio = "inherit" })
	assert(result.ok, "Linux distribution build failed for " .. target.name)
	Resources.Stage(".", "build/results/builds/local/share/desktop-companion/resources")
end

return Linux
