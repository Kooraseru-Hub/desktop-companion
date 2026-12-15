-- source/cargo/checks.luau
--!strict

local CargoChecks = {}

--# Modules

const Process = require("@lune/process")
const Fs = require("@lune/fs")
const Shape = require("@registry/shape")
const Task = require("@lune/task")
const Inputs = require("../../libraries/bootstrap/inputs")
const Serde = require("@lune/serde")
const Report = require("../../libraries/testing/preflight-report")
const PreflightChecks = require("../../libraries/testing/preflight-checks")
const Registrations = require("../../libraries/testing/registrations")

--# Types

export type Operation = "format" | "check" | "test" | "clippy" | "build"
export type Execution = { ok: boolean, code: number, stdout: string, stderr: string, executable: string? }

type Span = { is_primary: boolean, file_name: string, line_start: number, column_start: number }
type Diagnostic = { level: string, message: string, spans: { Span } }
type Event = { reason: string?, manifest_path: string?, message: Diagnostic? }
type Artifact = { reason: string?, executable: string?, target: { name: string, kind: { string } }? }
type Package = { edition: string, ["default-run"]: string }

--# Helpers

--- Decode one Cargo JSON diagnostic record.
local function decodeEvent(line: string): Event
	local decode: (Serde.Format, string) -> Event = Serde.decode
	return decode("json", line)
end

--- Resolve Cargo spans relative to the crate manifest and normalize Windows paths.
local function sourcePath(value: string, manifest: string?): string
	local path = value:gsub("\\", "/")
	if path:sub(1, 4) == "//?/" then
		path = path:sub(5)
	end
	if manifest and path:sub(1, 1) ~= "/" and not path:match("^%a:/") then
		local directory = manifest:gsub("\\", "/"):match("^(.*)/[^/]+$")
		if directory then
			path = `{directory}/{path}`
		end
	end
	return path
end

--- Read application identity and Rust edition from the workspace manifest.
local function packageFields()
	local decode: (Serde.Format, string) -> { package: Package } = Serde.decode
	local manifest = decode("toml", Fs.readFile("source/cargo/Cargo.toml"))
	assert(type(manifest.package) == "table", "missing Cargo package")
	return manifest.package
end

--# Functions

-- Formatting and native compilation are independent. Cargo owns parallel compilation
-- of its dependency graph; a single compiled lane shares one target/profile cache.
-- Collect all independent failures, and never stage a package until every check passes.
--- Run independent formatting and native work asynchronously, then join both lanes.
function CargoChecks.Pipeline(development: boolean?, execute: (Operation, boolean) -> ())
	local pending = 2
	local timings: { [string]: { elapsedMs: number, ok: boolean } } = {}
	local errors: { string } = {}
	local release = not development

	local function attempt(operation: Operation, optimized: boolean)
		print(`Rust / {operation} started`)
		local started = os.clock()
		local ok, message = pcall(execute, operation, optimized)
		timings[operation] = { elapsedMs = (os.clock() - started) * 1000, ok = ok }
		if not ok then
			table.insert(errors, `{operation}: {message}`)
		end
		print(`Rust / {operation} {if ok then "passed" else "failed"}`)
	end

	local function lane(run: () -> ())
		Task.spawn(function()
			local ok, message = pcall(run)
			if not ok then
				table.insert(errors, tostring(message))
			end
			pending -= 1
		end)
	end

	lane(function()
		attempt("format", false)
	end)
	lane(function()
		-- The test and binary targets may still have different feature sets.
		-- Use a common profile and directory so Cargo can reuse compatible units.
		attempt("test", release)
		attempt("clippy", release)
		attempt("build", release)
	end)
	while pending > 0 do
		Task.wait(0.01)
	end
	local diagnostics = Process.env.CI_HOST_DIAGNOSTICS
	if diagnostics and diagnostics ~= "" then
		Fs.writeDir(diagnostics)
		Fs.writeFile(diagnostics .. "/cargo-operations.json", Serde.encode("json", timings, true) .. "\n")
	end
	assert(#errors == 0, table.concat(errors, "\n"))
end

-- Retain Cargo's original diagnostic payload, including every span and compiler code.
--- Convert Cargo and rustfmt output to findings while preserving diagnostic spans.
function CargoChecks.Findings(stdout: string, stderr: string): { Report.Finding }
	local findings: { Report.Finding } = {}
	local seen: { [string]: boolean } = {}

	-- Read compiler messages one record at a time so ordinary Cargo output can be ignored.
	for line in stdout:gmatch("[^\r\n]+") do
		local ok, event = pcall(decodeEvent, line)
		if ok and type(event) == "table" and event.reason == "compiler-message" then
			local diagnostic = assert(event.message, "missing Cargo diagnostic")
			-- --all-targets can emit identical diagnostics for binary and test targets.
			local identity = `{event.manifest_path or ""}:{Serde.encode("json", diagnostic)}`
			if seen[identity] then
				continue
			end
			seen[identity] = true
			local primary = nil

			for _, span in diagnostic.spans or {} do
				if span.is_primary then
					primary = span
					break
				end
			end

			table.insert(findings, {
				severity = if diagnostic.level == "error"
					then "error"
					elseif diagnostic.level == "warning" then "warning"
					else "information",
				message = diagnostic.message,
				file = if primary then sourcePath(primary.file_name, event.manifest_path) else nil,
				line = if primary and primary.line_start >= 1 then primary.line_start else nil,
				column = if primary and primary.column_start >= 1 then primary.column_start else nil,
				diagnostic = diagnostic,
			})
		end
	end

	-- Rustfmt emits plain-text file locations, so recover those separately from Cargo diagnostics.
	for path, line in (stdout .. "\n" .. stderr):gmatch("Diff in ([^\r\n]-):(%d+):") do
		table.insert(findings, {
			severity = "error",
			message = "Formatting differs from expected output.",
			file = sourcePath(path, nil),
			line = tonumber(line),
		})
	end
	return findings
end

--- Return the default executable name declared by Cargo.
function CargoChecks.Application(): string
	return Shape.Text(packageFields()["default-run"], "Cargo default-run application")
end

-- Cargo reports the actual output path; callers must not reconstruct cache layout.
--- Read the single expected executable path from Cargo artifact events.
function CargoChecks.Executable(stdout: string, application: string): string
	local selected: string? = nil
	local decode: (Serde.Format, string) -> Artifact = Serde.decode

	-- Use the reported executable path so custom Cargo target directories work.
	for line in stdout:gmatch("[^\r\n]+") do
		local ok, raw = pcall(decode, "json", line)
		if not ok or type(raw) ~= "table" then
			continue
		end
		local executable = raw.executable
		local target = raw.target
		if
			raw.reason ~= "compiler-artifact"
			or type(executable) ~= "string"
			or type(target) ~= "table"
			or target.name ~= application
			or type(target.kind) ~= "table"
			or not table.find(target.kind, "bin")
		then
			continue
		end
		assert(not selected or selected == executable, "ambiguous application artifacts")
		selected = executable
	end
	return assert(selected, `Cargo did not report an executable for {application}`)
end

-- Full native builds and selected checks share the same command definitions and compiler cache.
--- Build the locked Cargo command line for the requested verification or build.
function CargoChecks.Arguments(
	operation: Operation,
	releaseTarget: string?,
	diagnostics: boolean?,
	releaseProfile: boolean?
): { string }
	local arguments = { "--config", "source/cargo/config.toml" }
	table.insert(arguments, if operation == "format" then "fmt" else operation)
	table.insert(arguments, "--manifest-path")
	table.insert(arguments, "source/cargo/Cargo.toml")

	-- Formatting checks the whole workspace without compiling or resolving dependencies.
	if operation == "format" then
		for _, argument in { "--all", "--check" } do
			table.insert(arguments, argument)
		end
		return arguments
	end

	-- Treat a stale lockfile as a verification failure instead of letting Cargo rewrite it.
	table.insert(arguments, "--locked")

	-- Package only the application binary. Workspace checks cover support crates too.
	if operation == "build" then
		table.insert(arguments, "--bin")
		table.insert(arguments, CargoChecks.Application())
	else
		table.insert(arguments, "--workspace")
	end

	-- Include test-only targets in lint coverage.
	if operation == "clippy" then
		table.insert(arguments, "--all-targets")
	end
	if releaseTarget then
		table.insert(arguments, "--target")
		table.insert(arguments, releaseTarget)
	end
	if releaseProfile == true or (releaseProfile == nil and releaseTarget and operation == "build") then
		table.insert(arguments, "--release")
	end
	if operation == "build" or operation == "test" then
		table.insert(arguments, "--timings")
	end

	-- Keep machine-readable diagnostics for tooling and rendered output for release builds.
	if diagnostics then
		table.insert(
			arguments,
			if operation == "build" then "--message-format=json-render-diagnostics" else "--message-format=json"
		)
	end

	-- Treat lint warnings as a failed verification.
	if operation == "clippy" then
		for _, argument in { "--", "-D", "warnings" } do
			table.insert(arguments, argument)
		end
	end
	return arguments
end

-- Generated runtime includes are invisible to cargo fmt's static module traversal.
--- Include discovered platform runtime modules in rustfmt checks.
function CargoChecks.RuntimeArguments(files: { string }): { string }
	local arguments = { "--edition", Shape.Text(packageFields().edition, "Rust edition"), "--check" }
	local roots = {}

	for _, path in files do
		if path:match("^hosts/[^/]+/runtime/mod%.rs$") then
			table.insert(roots, path)
		end
	end

	table.sort(roots)
	for _, path in roots do
		table.insert(arguments, path)
	end
	return arguments
end

--- Run Cargo and collect diagnostics and the selected executable when available.
function CargoChecks.Execute(
	operation: Operation,
	environment: { [string]: string }?,
	releaseTarget: string?,
	diagnostics: boolean?,
	releaseProfile: boolean?
): Execution
	local capture = diagnostics or operation == "build"
	local options: Process.ExecutionOptions = { env = environment, stdio = if capture then "default" else "inherit" }
	if operation == "build" then
		options.stdio = { stdout = "default", stderr = "inherit" }
	end
	local execution = Process.exec("cargo", CargoChecks.Arguments(operation, releaseTarget, capture, releaseProfile), options)
	local result: Execution =
		{ ok = execution.ok, code = execution.code, stdout = execution.stdout, stderr = execution.stderr }
	if operation == "build" then
		return {
			ok = result.ok,
			code = result.code,
			stdout = result.stdout,
			stderr = result.stderr,
			executable = if result.ok then CargoChecks.Executable(result.stdout, CargoChecks.Application()) else nil,
		}
	end
	if not result.ok or operation ~= "format" then
		return result
	end
	local arguments = CargoChecks.RuntimeArguments(Inputs.Files("hosts"))
	if #arguments == 3 then
		return result
	end
	local runtime = Process.exec("rustfmt", arguments, options)
	return {
		ok = runtime.ok,
		code = runtime.code,
		stdout = result.stdout .. runtime.stdout,
		stderr = result.stderr .. runtime.stderr,
	}

end

-- A process may be emulated; native compilation follows the installed compiler's host architecture.
--- Read the compiler host architecture, falling back to Lune's process architecture.
function CargoChecks.Architecture(): string
	local ok, result = pcall(Process.exec, "rustc", { "-vV" }, nil)
	if ok and result.ok then
		local architecture = result.stdout:match("host: ([%w_]+)%-")
		if architecture then
			return architecture
		end
	end
	return Process.arch
end

-- Language metadata and interpretation belong to the language provider, not the preflight dispatcher.
--- Register each Cargo operation with its diagnostics and execution contract.
function CargoChecks.Checks(execute: (Operation) -> Execution): { PreflightChecks.Check }
	local checks: { PreflightChecks.Check } = {}
	local function register(operation: Operation)
		local id = `rust.{operation}`
		local kind = if operation == "format" then "static" elseif operation == "test" then "test" else "compiler"
		table.insert(checks, {
			id = id,
			kind = kind,
			path = "source/cargo/Cargo.toml",
			diagnostics = if operation == "clippy"
				then {
					watch = { "**/*.rs", "**/Cargo.toml", "**/Cargo.lock", "source/cargo/**", "hosts/**/build.toml" },
				}
				else nil,
			Run = function(): Report.Result
				local available, probe = pcall(Process.exec, "cargo", { "--version" }, nil)
				if not available or not probe.ok then
					return {
						check_id = id,
						kind = kind,
						status = "unavailable",
						findings = { { severity = "error", message = "Cargo is unavailable" } },
					}
				end
				local ok, result = pcall(execute, operation)
				if not ok then
					return {
						check_id = id,
						kind = kind,
						status = "unavailable",
						findings = { { severity = "error", message = tostring(result) } },
					}
				end
				local findings = CargoChecks.Findings(result.stdout, result.stderr)
				if not result.ok and #findings == 0 then
					table.insert(findings, { severity = "error", message = result.stderr .. result.stdout })
				end
				return {
					check_id = id,
					kind = kind,
					status = if result.ok then "passed" else "failed",
					findings = findings,
					stdout = result.stdout,
					stderr = result.stderr,
				}
			end,
		})
	end

	for _, check in Registrations.Read("source/cargo/tests") do
		table.insert(checks, PreflightChecks.Registered(check))
	end
	register("format")
	register("check")
	register("test")
	register("clippy")

	return checks
end

return CargoChecks
