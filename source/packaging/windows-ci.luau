-- source/packaging/windows-ci.luau
--!strict

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Process = require("@lune/process")
local Build = require("../build")
local host = assert(Process.env.CI_HOST_TARGET, "select a Windows package")
local architecture = Process.arch
local suffix = if architecture == "aarch64" then "arm64" else "x64"
assert(host == "windows-" .. suffix, "Windows package needs a matching native runner")
assert(Process.env.CI_BUILD_TARGET == "windows-" .. architecture, "Windows package target mismatch")

Build.Run()

local revision = Process.exec("git", { "rev-parse", "HEAD" })
assert(revision.ok, "cannot identify the compiled checkout")
local commit = assert(revision.stdout:match("^([a-f0-9]+)%s*$"), "invalid source commit")
assert(#commit == 40, "expected a full Git source commit")
local provenance = {
	version = 1,
	revision = commit,
	host = host,
	target = Process.env.CI_BUILD_TARGET,
	toolchain = Process.env.RUSTUP_TOOLCHAIN,
	profile = if Process.env.CI_BUILD_PROFILE == "development" then "development" else "release",
}
Fs.writeFile("build/results/builds/local/share/desktop-companion/build.json", Serde.encode("json", provenance, true) .. "\n")

local runtime = Process.exec(
	"node",
	{ "source/packaging/windows-runtime.cjs", "build/results/builds/local", architecture },
	{ stdio = "inherit" }
)
assert(runtime.ok, "Windows runtime staging failed")

local destination = "build/artifacts/application"
Fs.writeDir(destination)
local archive = `{destination}/{host}.zip`
local result = Process.exec(
	"tar.exe",
	{ "-a", "-cf", archive, "-C", "build/results/builds/local", "bin", "share" },
	{ stdio = "inherit" }
)
assert(result.ok, "Windows package archive failed")
