-- source/packaging/windows-ci.luau
--!strict

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Build = require("../build")
local host = assert(Process.env.CI_HOST_TARGET, "select a Windows package")
local architecture = Process.arch
local suffix = if architecture == "aarch64" then "arm64" else "x64"
assert(host == "windows-" .. suffix, "Windows package needs a matching native runner")
assert(Process.env.CI_BUILD_TARGET == "windows-" .. architecture, "Windows package target mismatch")

Build.Run()

local destination = "build/artifacts/application"
Fs.writeDir(destination)
local archive = `{destination}/{host}.zip`
local result = Process.exec(
	"tar.exe",
	{ "-a", "-cf", archive, "-C", "build/results/builds/local", "bin", "share" },
	{ stdio = "inherit" }
)
assert(result.ok, "Windows package archive failed")
