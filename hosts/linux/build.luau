-- hosts/linux/build.luau
--!strict

local Linux = {}

--# Modules

local Process = require("@lune/process")
local Resources = require("../../source/packaging/resources")

--# Functions

function Linux.Run(target: string)

	assert(target == "linux-x64" or target == "linux-arm64", "unsupported Linux target")
	local platform = if target == "linux-arm64" then "linux/arm64" else "linux/amd64"
	local docker = Process.exec("docker", { "info", "--format", "{{.OSType}}" })
	assert(docker.ok and docker.stdout:match("^linux%s*$"), "Linux packaging requires a Linux Docker engine")
	local buildx = Process.exec("docker", { "buildx", "version" })
	assert(buildx.ok, "Buildx is required to honor the Dockerfile-specific context exclusions")
	local result = Process.exec("docker", {
		"buildx", "build", "--platform", platform, "--progress=plain",
		"--file", "hosts/linux/Dockerfile", "--output", "type=local,dest=build/results/builds/local", ".",
	}, { stdio = "inherit" })
	assert(result.ok, "Linux distribution build failed for " .. target)
	Resources.Stage(".", "build/results/builds/local/share/desktop-companion/resources")
end

return Linux
