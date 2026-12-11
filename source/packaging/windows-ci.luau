--!strict

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Build = require("../build")
local host = assert(Process.env.CI_HOST_TARGET, "select a Windows package")
local targets = { ["windows-arm64"] = "windows-aarch64", ["windows-x64"] = "windows-x86_64" }
local target = assert(targets[host], "unknown Windows package")
assert(Process.env.CI_BUILD_TARGET == target, "Windows package target mismatch")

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
