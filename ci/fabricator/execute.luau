-- ci/fabricator/execute.luau
--!strict

local Execute = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local ConfigModule = require("@registry/config")
local Catalogue = require("@registry/catalogue")
local Files = require("../../libraries/bootstrap/files")
local Targets = require("./targets")
local Shell = require("../../libraries/bootstrap/shell")

--# Types

export type Target = { runner: string }
export type Decision = { Execute: boolean, Reason: string? }

--# Functions

function Execute.Coverage(target: Target): Decision
	if target.runner:match("^ubuntu") then
		return { Execute = true }
	end

	return {
		Execute = false,
		Reason = `Native runner unavailable through local act: {target.runner}; build remains unverified`,
	}
end

function Execute.Build(config: ConfigModule.Config, target: ConfigModule.BuildEntry)
	Fs.writeDir("build/debug/logs")
	local container: string? = nil
	local environment: { [string]: string } = table.clone(target.environment or {})
	environment.CARGO_TARGET_DIR = "build/temp/cargo"
	environment.CI_BUILD_TARGET = target.name
	environment.CI_TARGET_TRIPLE = target.target or ""

	local function command(argv: { string }): Process.Execution
		local arguments = table.clone(argv)
		local executable = table.remove(arguments, 1)
		if not executable then
			error("missing command executable", 0)
		end

		if container then
			local dockerArguments = { "exec", "--workdir", "/workspace" }

			for key, value in environment do
				table.insert(dockerArguments, "--env")
				table.insert(dockerArguments, `{key}={value}`)
			end
			table.insert(dockerArguments, container)
			table.insert(dockerArguments, executable)

			for _, argument in arguments do
				table.insert(dockerArguments, argument)
			end

			return Process.exec("docker", dockerArguments, { stdio = "inherit" })
		end

		local sourceDirectory = Process.env.CI_SOURCE_DIR
		if
			sourceDirectory
			and executable:find("[/\\]")
			and not executable:match("^[/\\]")
			and not executable:match("^%a:")
		then
			executable = `{sourceDirectory}/{executable}`
		end

		return Process.exec(Shell.Resolve(executable), arguments, {
			env = environment,
			cwd = Process.env.CI_SOURCE_DIR,
			stdio = "inherit",
		})
	end

	local function prepare()
		if not target.image or target.image == "" then
			return
		end

		local image = Catalogue.Image(target.image)
		local imageRecord = Serde.decode("json", Fs.readFile("build/temp/staging/selected-image/image.json")) :: {
			name: string,
			platform: string,
			base: string,
			tag: string?,
			id: string,
		}
		if imageRecord.name ~= image.name or imageRecord.platform ~= image.platform or imageRecord.base ~= image.base then
			error("selected image definition mismatch", 0)
		end

		local tag = imageRecord.tag or `template-ci/{image.name}:generated`

		if Process.env.CI_BUILD_SPEC then
			local spec = Serde.decode("json", Process.env.CI_BUILD_SPEC) :: ConfigModule.BuildSpec
			if tag ~= `template-ci/{image.name}:{spec.image_artifact}` then
				error("selected image identity mismatch", 0)
			end
		end

		local loaded = Process.exec("docker", { "load", "--input", "build/temp/staging/selected-image/image.tar" })
		if not loaded.ok then
			error(`could not load generated build image: {loaded.stderr}`, 0)
		end

		local inspected = Process.exec("docker", { "image", "inspect", tag, "--format", "{{json .}}" })
		if not inspected.ok then
			error("could not inspect loaded build image", 0)
		end

		local imageIdentity = Serde.decode("json", inspected.stdout) :: { Id: string, Os: string, Architecture: string }
		if imageIdentity.Id ~= imageRecord.id or `{imageIdentity.Os}/{imageIdentity.Architecture}` ~= image.platform then
			error("loaded image identity or platform mismatch", 0)
		end

		local staging = `build/temp/work/container-input/{target.name}`
		Files.Reset(staging)
		local listing = Process.exec("git", { "ls-files", "--cached", "--others", "--exclude-standard", "-z" })
		if not listing.ok then
			error("could not enumerate repository inputs", 0)
		end

		if Process.env.CI_SOURCE_DIR then
			Files.Copy(Process.env.CI_SOURCE_DIR, staging)
		else
			for path in listing.stdout:gmatch("[^%z]+") do
				ConfigModule.Relative(path)
				if Fs.isFile(path) or Fs.isDir(path) then
					Files.Copy(path, `{staging}/{path}`)
				end
			end
		end

		local created = Process.exec("docker", {
			"create",
			"--platform",
			image.platform,
			"--workdir",
			"/workspace",
			imageRecord.id,
			"sh",
			"-c",
			"while :; do sleep 3600; done",
		})
		if not created.ok then
			error(`could not create build container: {created.stderr}`, 0)
		end

		local identifier = created.stdout:gsub("%s+$", "")
		container = identifier

		local copied = Process.exec("docker", { "cp", `{staging}/.`, `{identifier}:/workspace` })
		if not copied.ok then
			error(`could not copy repository inputs: {copied.stderr}`, 0)
		end

		local started = Process.exec("docker", { "start", identifier })
		if not started.ok then
			error("could not start build container", 0)
		end

		if not command({ "mkdir", "-p", "build" }).ok then
			error("could not create container output directory", 0)
		end
	end

	local function run()
		prepare()
		local probes: { ConfigModule.Probe } = target.probes or {}

		for index, probe in probes do
			local result = command(probe.argv)
			Fs.writeFile(`build/debug/logs/probe-{index}.log`, `{result.stdout}{result.stderr}`)
			if result.code ~= probe.code then
				error(`toolchain probe failed for {target.name}: {result.stderr}`, 0)
			end
			if probe.stdout_contains and not result.stdout:find(probe.stdout_contains, 1, true) then
				error("unexpected toolchain output", 0)
			end
		end

		local commands = table.clone(config.build.commands)

		for _, project in config.targets do
			for _, argv in Targets.Commands(project) do
				table.insert(commands, argv)
			end
		end

		for index, argv in commands do
			local result = command(argv)
			local logPath = `build/debug/logs/command-{index}.log`
			Fs.writeFile(logPath, `{result.stdout}{result.stderr}`)

			if not result.ok then
				local diagnostic = if result.stderr ~= "" then result.stderr else result.stdout
				local preview = diagnostic:sub(-4000)
				error(`project command failed for {target.name} (exit {result.code}; log {logPath}): {preview}`, 0)
			end
		end

		if #commands == 0 then
			Fs.writeFile("build/debug/logs/build.log", "No project build commands configured.\n")
		end

		return true
	end

	local ok, failure = pcall(run)

	if container then
		local copied = Process.exec("docker", { "cp", `{container}:/workspace/build/.`, "build/" })

		if ok and not copied.ok then
			ok, failure = false, copied.stderr
		end
		Process.exec("docker", { "rm", "--force", container })
	end

	if not ok then
		error(tostring(failure), 0)
	end

	if not container and Process.env.CI_SOURCE_DIR and Process.env.CI_SOURCE_DIR ~= Process.cwd then
		for _, path in config.build.package_paths do
			Files.Copy(`{Process.env.CI_SOURCE_DIR}/{path}`, path)
		end
	end
end

function Execute.Run()
	local config = ConfigModule.Read()
	local name = Process.env.CI_BUILD_TARGET or Catalogue.Targets(config)[1].name

	if Process.env.CI_BUILD_SPEC then
		local entry = Serde.decode("json", Process.env.CI_BUILD_SPEC) :: ConfigModule.BuildSpec
		config.build = entry.build
		config.targets = Targets.Validate(entry.project_targets or {})
		Execute.Build(config, entry)
	else
		Targets.Discover(config.targets)
		Execute.Build(config, Catalogue.Target(config, name))
	end
end

return Execute
