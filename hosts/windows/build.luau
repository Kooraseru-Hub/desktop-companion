-- hosts/windows/build.luau
--!strict

local Windows = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Resources = require("../../source/packaging/resources")
local CargoChecks = require("../../source/cargo/checks")
local CargoCheckTests = require("../../source/cargo/tests/checks")
local PreflightChecks = require("../../ci/libraries/testing/preflight-checks")
local Hosts = require("../../ci/libraries/registry/hosts")
local Shape = require("../../ci/libraries/registry/shape")

--# Helpers

local function run(program: string, arguments: { string }, environment: { [string]: string })

	local result = Process.exec(program, arguments, { env = environment, stdio = "inherit" })
	assert(result.ok, "Windows build operation failed: " .. program)
end

--# Functions

-- Prefer the runner's prepared environment; local native jobs can discover the
-- same Visual Studio installation without PowerShell or a second build script.
function Windows.Toolchain(target: Hosts.Target): { [string]: string }
	assert(Process.os == "windows", "Windows targets require a native Windows runner")
	local triple = Shape.Text(target.configuration.target, "compiler target")
	local architecture = Shape.Text(target.configuration.msvc_arch, "MSVC architecture")
	local environment: { [string]: string } = {}
	for _, key in
		{ "VCToolsInstallDir", "VSCMD_ARG_HOST_ARCH", "VSCMD_ARG_TGT_ARCH", "PATH", "INCLUDE", "LIB", "LIBPATH" }
	do
		if Process.env[key] then
			environment[key] = Process.env[key]
		end
	end
	local tools, host = environment.VCToolsInstallDir, environment.VSCMD_ARG_HOST_ARCH
	local linker = if tools and host
		then tools:gsub("\\", "/"):gsub("/$", "") .. "/bin/Host" .. host .. "/" .. architecture .. "/link.exe"
		else ""
	if environment.VSCMD_ARG_TGT_ARCH ~= architecture or not Fs.isFile(linker) then
		local programs = Process.env["ProgramFiles(x86)"] or "C:/Program Files (x86)"
		local installation = Process.exec(programs .. "/Microsoft Visual Studio/Installer/vswhere.exe", {
			"-products",
			"*",
			"-find",
			"VC/Tools/MSVC/*/bin/Host*/" .. architecture .. "/link.exe",
		})
		assert(installation.ok, "cannot discover installed MSVC linkers")
		local nativeArchitecture = Process.env.PROCESSOR_ARCHITEW6432 or Process.env.PROCESSOR_ARCHITECTURE or ""
		local preferred = if nativeArchitecture:lower() == "arm64" or CargoChecks.Architecture() == "aarch64"
			then "arm64"
			else "x64"
		linker = ""
		for candidate in installation.stdout:gmatch("[^\r\n]+") do
			local normalized = candidate:gsub("\\", "/")
			local directory, selectedHost = normalized:match("^(.*)/bin/Host([^/]+)/[^/]+/link%.exe$")
			if
				directory
				and selectedHost
				and Fs.isFile(directory .. "/lib/" .. architecture .. "/libcmt.lib")
				and Fs.isFile(directory .. "/include/vcruntime.h")
				and (linker == "" or selectedHost:lower() == preferred)
			then
				tools, host, linker = directory, selectedHost:lower(), normalized
				if host == preferred then
					break
				end
			end
		end
		assert(tools and host and linker ~= "", "Visual Studio has no installed linker for " .. architecture)
		-- Discover actual tool and SDK payloads rather than assuming optional developer-shell scripts exist.
		local kits = Process.exec(
			"reg.exe",
			{ "query", "HKLM\\SOFTWARE\\Microsoft\\Windows Kits\\Installed Roots", "/v", "KitsRoot10", "/reg:64" }
		)
		assert(kits.ok, "Windows SDK registration is unavailable")
		local sdk = assert(kits.stdout:match("KitsRoot10%s+REG_SZ%s+([^\r\n]+)"), "Windows SDK root is missing")
			:gsub("\\", "/")
			:gsub("/$", "")
		local versions = Fs.readDir(sdk .. "/Lib")
		table.sort(versions)
		local version: string? = nil
		for index = #versions, 1, -1 do
			local candidate = versions[index]
			if
				Fs.isFile(sdk .. "/Lib/" .. candidate .. "/um/" .. architecture .. "/kernel32.lib")
				and Fs.isFile(sdk .. "/Lib/" .. candidate .. "/ucrt/" .. architecture .. "/ucrt.lib")
			then
				version = candidate
				break
			end
		end
		assert(version, "Windows SDK has no libraries for " .. architecture)
		local includes = { tools .. "/include" }
		for _, part in { "ucrt", "shared", "um", "winrt" } do
			local directory = sdk .. "/Include/" .. version .. "/" .. part
			assert(Fs.isDir(directory), "missing Windows SDK headers: " .. directory)
			table.insert(includes, directory)
		end
		environment.VCToolsInstallDir = tools .. "/"
		environment.VSCMD_ARG_HOST_ARCH = host
		environment.VSCMD_ARG_TGT_ARCH = architecture
		environment.INCLUDE = table.concat(includes, ";")
		environment.LIB = table.concat({
			tools .. "/lib/" .. architecture,
			sdk .. "/Lib/" .. version .. "/ucrt/" .. architecture,
			sdk .. "/Lib/" .. version .. "/um/" .. architecture,
		}, ";")
		environment.PATH = assert(linker:match("^(.*)/[^/]+$"))
			.. ";"
			.. sdk
			.. "/bin/"
			.. version
			.. "/"
			.. host
			.. ";"
			.. (Process.env.PATH or "")
	end
	assert(Fs.isFile(linker), "missing MSVC linker: " .. linker)
	environment.CARGO_TARGET_DIR = Process.cwd:gsub("\\", "/") .. "/build/temp/cargo"
	environment.CARGO_BUILD_JOBS = Process.env.CARGO_BUILD_JOBS or "2"
	environment["CARGO_TARGET_" .. triple:upper():gsub("-", "_") .. "_LINKER"] = linker
	return environment
end

local function check(operation: CargoChecks.Operation, target: Hosts.Target): CargoChecks.Execution
	if operation == "format" then
		return CargoChecks.Execute(operation, nil, nil, true)
	end
	return CargoChecks.Execute(operation, Windows.Toolchain(target), nil, true)
end

function Windows.Architecture(): string
	return CargoChecks.Architecture()
end

function Windows.Checks(target: Hosts.Target)
	local checks = CargoChecks.Checks(function(operation)
		return check(operation, target)
	end)
	table.insert(
		checks,
		PreflightChecks.Suite("rust.provider.tests", "source/cargo/tests/checks.luau", CargoCheckTests)
	)
	return checks
end

function Windows.Run(target: Hosts.Target, development: boolean?)

	local environment = Windows.Toolchain(target)
	local triple = Shape.Text(target.configuration.target, "compiler target")
	local operations: { CargoChecks.Operation } = { "format", "check", "test", "clippy", "build" }
	for _, operation in operations do
		local result = CargoChecks.Execute(operation, environment, if development then nil else triple)
		assert(result.ok, "Windows Rust operation failed: " .. operation)
	end
	local executable = if development
		then "build/temp/cargo/debug/desktop-companion.exe"
		else "build/temp/cargo/" .. triple .. "/release/desktop-companion.exe"
	run(executable, { "--windows-host-check" }, environment)
	Resources.Stage(".", "build/results/builds/local/share/desktop-companion/resources")
	Fs.writeDir("build/results/builds/local/bin")
	Fs.copy(executable, "build/results/builds/local/bin/desktop-companion.exe", true)
end

return Windows
