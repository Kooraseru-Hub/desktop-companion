-- ci/fabricator/tests/targets.luau
--!strict

local Test = require("../../libraries/testing/test")

--# Modules

local Targets = require("../targets")
local Fs = require("@lune/fs")
local Config = require("../../libraries/registry/config")
local BuildExecutor = require("../execute")

--# Types

type Input = { Targets: unknown, Select: { string }?, CargoConfig: boolean?, ShellProbe: boolean? }

--# Helpers

local function cargoConfig(): boolean
	local path = "build/temp/tests/cargo-configuration"
	Fs.writeDir(path)
	local filename = path .. "/config.toml"
	if Fs.isFile(filename) then Fs.removeFile(filename) end
	local target: Targets.Target = { id = "application", system = "cargo", path = path }
	local plain = Targets.Commands(target)[1]
	assert(plain[1] == "cargo" and plain[2] == "build", "Cargo must not require a configuration file")
	Fs.writeFile(filename, "[build]\n")
	local configured = Targets.Commands(target)[1]
	Fs.removeFile(filename)
	assert(configured[1] == "cargo" and configured[2] == "--config" and configured[3] == filename, "Cargo configuration not forwarded explicitly")
	assert(table.find(configured, "build") and table.find(configured, path .. "/Cargo.toml"), "Cargo manifest path changed")
	return true
end

-- The CI executor must select native Git Bash on Windows, not WSL's bash.exe.
-- Exercise the same Process.exec path used by actual application build commands.
local function shellProbe(): boolean
	local config = Config.Read()
	config.build.commands = {}
	config.build.package_paths = {}
	config.targets = {}

	BuildExecutor.Run(config, {
		name = "git-bash-smoke",
		runner = config.build.runner,
		probes = {
			{ argv = { "bash", "-c", "printf CI_GIT_BASH_OK" }, code = 0, stdout_contains = "CI_GIT_BASH_OK" },
		},
	})
	return true
end

local function validate(input: Input): boolean
	if input.CargoConfig then return cargoConfig() end
	if input.ShellProbe then return shellProbe() end
	return (
		pcall(function()
			local targets = Targets.Validate(input.Targets)
			Targets.Select(targets, input.Select)
		end)
	)
end

--# Declaration

local definition: Test.Definition<Input, boolean> = {
	Name = "Explicit project targets",
	Execute = validate,
	Cases = {
		{ Name = "No mandatory application language", Input = { Targets = {} }, Expected = true },
		{ Name = "Optional Cargo config is passed explicitly", Input = { Targets = {}, CargoConfig = true }, Expected = true },
		{ Name = "Executor selects a usable Bash shell", Input = { Targets = {}, ShellProbe = true }, Expected = true },
		{
			Name = "Cargo source",
			Input = { Targets = { { id = "app", system = "cargo", path = "source/custom" } } },
			Expected = true,
		},
		{
			Name = "Non-Rust source",
			Input = { Targets = { { id = "native", system = "cmake", path = "source/cpp" } } },
			Expected = true,
		},
		{
			Name = "Unknown build system",
			Input = { Targets = { { id = "app", system = "magic", path = "source" } } },
			Expected = false,
		},
		{
			Name = "Traversal",
			Input = { Targets = { { id = "app", system = "cargo", path = "../outside" } } },
			Expected = false,
		},
		{
			Name = "Unsafe output identifier",
			Input = { Targets = { { id = "../app", system = "cmake", path = "source" } } },
			Expected = false,
		},
		{
			Name = "Unknown fields",
			Input = { Targets = { { id = "app", system = "cargo", path = "source", version = 1 } } },
			Expected = false,
		},
		{ Name = "Unknown selection", Input = { Targets = {}, Select = { "missing" } }, Expected = false },
		{
			Name = "Select CMake independently",
			Input = {
				Targets = {
					{ id = "rust", system = "cargo", path = "source/rust" },
					{ id = "native", system = "cmake", path = "source/native" },
				},
				Select = { "native" },
			},
			Expected = true,
		},
	},
}

return Test.new(definition)
