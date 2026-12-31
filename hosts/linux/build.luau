-- hosts/linux/build.luau
--!strict

const Process = require("@lune/process")
const Resources = require("../../source/packaging/resources")

local Linux = {}

--- Build the Linux distribution and stage its factory resources.
function Linux.Run(platform: string)
	assert(platform == "linux/amd64", "unsupported Linux package platform: " .. platform)
	local docker = Process.exec("docker", { "info", "--format", "{{.OSType}}" })
	assert(docker.ok and docker.stdout:match("^linux%s*$"), "Linux packaging requires a Linux Docker engine")
	local buildx = Process.exec("docker", { "buildx", "version" })
	assert(buildx.ok, "Buildx is required to honor the Dockerfile-specific context exclusions")
	local stage = "build/results/builds/linux"
	local result = Process.exec("docker", {
		"buildx",
		"build",
		"--platform",
		platform,
		"--progress=plain",
		"--file",
		"hosts/linux/Dockerfile",
		"--output",
		"type=local,dest=" .. stage,
		".",
	}, { stdio = "inherit" })
	assert(result.ok, "Linux distribution build failed")
	Resources.Stage(".", stage .. "/share/desktop-companion/resources")
end

return Linux
