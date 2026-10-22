-- source/build.luau
--!strict

local Build = {}

--# Modules

local Process = require("@lune/process")
local Windows = require("../hosts/windows/build")
local Linux = require("../hosts/linux/build")
local ResourceTests = require("./packaging/tests/resources")

--# Functions

-- CI owns invocation and evidence; hosts own how the selected application builds.
function Build.Run(arguments: { string }?)

	assert(Process.env.GITHUB_ACTIONS == "true", "Use GitHub Local Actions to build or test this project")
	local target = assert(Process.env.CI_BUILD_TARGET, "workflow did not select a build target")
	local development = Process.env.CI_BUILD_PROFILE == "development"
	assert(not development or Process.env.ACT == "true", "development profile is local-only")
	if target == "native" then
		assert(development, "native target selection requires a local development run")
		target = (if Process.os == "windows" then "windows-" elseif Process.os == "linux" then "linux-" else error("No native host for this operating system")) .. (if Process.arch == "aarch64" then "arm64" else "x64")
	end
	if arguments and #arguments > 0 then
		assert(#arguments == 1 and arguments[1] == "--toolchain", "unexpected project build arguments")
		Windows.Toolchain(target)
		return
	end
	ResourceTests:Run()
	if target == "windows-x64" or target == "windows-arm64" then
		Windows.Run(target, development)
	elseif target == "linux-x64" or target == "linux-arm64" then
		Linux.Run(target)
	else
		error("unsupported application target: " .. target)
	end
end

return Build
