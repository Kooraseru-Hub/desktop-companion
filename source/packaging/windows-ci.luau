-- source/packaging/windows-ci.luau
--!strict

const Fs = require("@lune/fs")
const Serde = require("@lune/serde")
const Process = require("@lune/process")
const Build = require("../build")
const host = assert(Process.env.CI_HOST_TARGET, "select a Windows package")
const architecture = Process.arch
const suffix = if architecture == "aarch64" then "arm64" else "x64"
assert(host == "windows-" .. suffix, "Windows package needs a matching native runner")
assert(Process.env.CI_BUILD_TARGET == "windows-" .. architecture, "Windows package target mismatch")

Build.Run()

const revision = Process.exec("git", { "rev-parse", "HEAD" })
assert(revision.ok, "cannot identify the compiled checkout")
const commit = assert(revision.stdout:match("^([a-f0-9]+)%s*$"), "invalid source commit")
assert(#commit == 40, "expected a full Git source commit")
const provenance = {
	version = 1,
	revision = commit,
	host = host,
	target = Process.env.CI_BUILD_TARGET,
	toolchain = Process.env.RUSTUP_TOOLCHAIN,
	profile = if Process.env.CI_BUILD_PROFILE == "development" then "development" else "release",
}
Fs.writeFile("build/results/builds/local/share/desktop-companion/build.json", Serde.encode("json", provenance, true) .. "\n")

const runtime = Process.exec(
	"node",
	{ "source/packaging/windows-runtime.cjs", "build/results/builds/local", architecture },
	{ stdio = "inherit" }
)
assert(runtime.ok, "Windows runtime staging failed")

const destination = "build/artifacts/application"
Fs.writeDir(destination)
const archive = `{destination}/{host}.zip`
const result = Process.exec(
	"tar.exe",
	{ "-a", "-cf", archive, "-C", "build/results/builds/local", "bin", "share" },
	{ stdio = "inherit" }
)
assert(result.ok, "Windows package archive failed")
