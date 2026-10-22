-- hosts/windows/build.luau
--!strict

local Windows = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Resources = require("../../source/packaging/resources")

--# Helpers

local function run(program: string, arguments: { string }, environment: { [string]: string })

	local result = Process.exec(program, arguments, { env = environment, stdio = "inherit" })
	assert(result.ok, "Windows build operation failed: " .. program)
end

--# Functions

-- Prefer the runner's prepared environment; local native jobs can discover the
-- same Visual Studio installation without PowerShell or a second build script.
function Windows.Toolchain(target: string): { [string]: string }

	assert(Process.os == "windows", "Windows targets require a native Windows runner")
	assert(target == "windows-x64" or target == "windows-arm64", "unsupported Windows target")
	local triple = if target == "windows-arm64" then "aarch64-pc-windows-msvc" else "x86_64-pc-windows-msvc"
	local architecture = if target == "windows-arm64" then "arm64" else "x64"
	local environment: { [string]: string } = {}
	for _, key in { "VCToolsInstallDir", "VSCMD_ARG_HOST_ARCH", "VSCMD_ARG_TGT_ARCH", "PATH", "INCLUDE", "LIB", "LIBPATH" } do
		local value = Process.env[key]
		if value then
			environment[key] = value
		end
	end
	if not environment.VCToolsInstallDir then
		local programs = Process.env["ProgramFiles(x86)"] or "C:/Program Files (x86)"
		local installation = Process.exec(programs .. "/Microsoft Visual Studio/Installer/vswhere.exe", { "-latest", "-products", "*", "-requires", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath" })
		assert(installation.ok and installation.stdout:match("%S"), "Visual Studio C++ build tools are required")
		local directory = installation.stdout:gsub("%s+$", "")
		local host = if Process.arch == "aarch64" then "arm64" else "x64"
		assert(not directory:find('[%%"\r\n]'), "unsupported Visual Studio installation path")
		-- A generated batch file avoids cmd.exe's special quoting rules around
		-- executable paths containing spaces. It is temporary native integration.
		Fs.writeDir("build/temp/work/msvc")
		local script = "build/temp/work/msvc/environment-" .. architecture .. ".cmd"
		Fs.writeFile(script, '@echo off\r\ncall "' .. directory .. '/Common7/Tools/VsDevCmd.bat" -no_logo -host_arch=' .. host .. ' -arch=' .. architecture .. ' >nul\r\nif errorlevel 1 exit /b %errorlevel%\r\nset\r\n')
		local scriptPath = script:gsub("/", "\\")
		local initialized = Process.exec("cmd.exe", { "/d", "/c", scriptPath })
		Fs.removeFile(script)
		assert(initialized.ok, "could not initialize Visual Studio C++ environment: " .. initialized.stderr)
		for line in initialized.stdout:gmatch("[^\r\n]+") do
			local key, value = line:match("^([^=]+)=(.*)$")
			if key and value then
				for _, name in { "VCToolsInstallDir", "VSCMD_ARG_HOST_ARCH", "VSCMD_ARG_TGT_ARCH", "PATH", "INCLUDE", "LIB", "LIBPATH" } do
					if key:lower() == name:lower() then
						environment[name] = value
					end
				end
			end
		end
	end
	local tools = assert(environment.VCToolsInstallDir, "missing MSVC tools directory")
	local host = assert(environment.VSCMD_ARG_HOST_ARCH, "missing MSVC host architecture")
	assert(environment.VSCMD_ARG_TGT_ARCH == architecture, "MSVC environment differs from selected target")
	local linker = tools:gsub("\\", "/"):gsub("/$", "") .. "/bin/Host" .. host .. "/" .. architecture .. "/link.exe"
	assert(Fs.isFile(linker), "missing MSVC linker: " .. linker)
	environment.CARGO_TARGET_DIR = Process.cwd:gsub("\\", "/") .. "/build/temp/cargo"
	environment.CARGO_BUILD_JOBS = Process.env.CARGO_BUILD_JOBS or "2"
	environment["CARGO_TARGET_" .. triple:upper():gsub("-", "_") .. "_LINKER"] = linker
	return environment
end

function Windows.Run(target: string, development: boolean?)

	local environment = Windows.Toolchain(target)
	local triple = if target == "windows-arm64" then "aarch64-pc-windows-msvc" else "x86_64-pc-windows-msvc"
	local manifest = "source/cargo/Cargo.toml"
	local configuration = "source/cargo/config.toml"
	run("cargo", { "--config", configuration, "fmt", "--manifest-path", manifest, "--all", "--check" }, environment)
	run("cargo", { "--config", configuration, "check", "--locked", "--manifest-path", manifest, "--workspace" }, environment)
	-- Native development shares the ordinary debug cache. Distribution builds
	-- explicitly select their target triple so output cannot be mislabeled.
	local test = { "--config", configuration, "test", "--locked", "--manifest-path", manifest, "--workspace" }
	local lint = { "clippy", "--config", configuration, "--locked", "--manifest-path", manifest, "--workspace", "--all-targets" }
	local build = { "--config", configuration, "build", "--locked", "--manifest-path", manifest, "--bin", "desktop-companion" }
	if not development then
		for _, arguments in { test, lint, build } do
			table.insert(arguments, "--target")
			table.insert(arguments, triple)
		end
		table.insert(build, "--release")
	end
	for _, argument in { "--", "-D", "warnings" } do
		table.insert(lint, argument)
	end
	run("cargo", test, environment)
	run("cargo", lint, environment)
	run("cargo", build, environment)
	local executable = if development then "build/temp/cargo/debug/desktop-companion.exe" else "build/temp/cargo/" .. triple .. "/release/desktop-companion.exe"
	run(executable, { "--windows-host-check" }, environment)
	Resources.Stage(".", "build/results/builds/local/share/desktop-companion/resources")
	Fs.writeDir("build/results/builds/local/bin")
	Fs.copy(executable, "build/results/builds/local/bin/desktop-companion.exe", true)
end

return Windows
