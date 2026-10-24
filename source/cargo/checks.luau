-- source/cargo/checks.luau
--!strict

local CargoChecks = {}

--# Modules

local Process = require("@lune/process")
local Fs = require("@lune/fs")
local Shape = require("@registry/shape")
local Task = require("@lune/task")
local Inputs = require("../../libraries/bootstrap/inputs")
local Serde = require("@lune/serde")
local Report = require("../../libraries/testing/preflight-report")
local PreflightChecks = require("../../libraries/testing/preflight-checks")
local Registrations = require("../../libraries/testing/registrations")

--# Types

export type Operation = "format" | "check" | "test" | "clippy" | "build"
export type Execution = { ok: boolean, code: number, stdout: string, stderr: string, executable: string? }

type Span = { is_primary: boolean, file_name: string, line_start: number, column_start: number }
type Diagnostic = { level: string, message: string, spans: { Span } }
type Event = { reason: string?, manifest_path: string?, message: Diagnostic? }

--# Helpers

local function decodeEvent(line: string): Event
	return Serde.decode("json", line) :: Event
end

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

--# Functions

-- Test compilation and all-target Clippy already establish compiler checking.
-- Distribution compilation has its own target directory and can run alongside them.
-- Always join both branches, including on failure, before the caller handles artifacts.
function CargoChecks.Pipeline(development: boolean?, execute: (Operation, boolean) -> ())
	execute("format", false)
	local function verify()
		for _, operation in { "test", "clippy" } do
			execute(operation :: Operation, false)
		end
	end
	if development then
		verify()
		execute("build", false)
		return
	end
	local pending = 2
	local errors: { string } = {}
	local function branch(name: string, operation: () -> ())
		Task.spawn(function()
			print(`Rust / {name} started`)
			local ok, message = pcall(operation)
			if not ok then
				table.insert(errors, `{name}: {message}`)
			end
			print(`Rust / {name} {if ok then "passed" else "failed"}`)
			pending -= 1
		end)
	end
	branch("release", function()
		execute("build", true)
	end)
	branch("verification", verify)
	while pending > 0 do
		Task.wait(0.01)
	end
	assert(#errors == 0, table.concat(errors, "\n"))
end

-- Retain Cargo's original diagnostic payload, including every span and compiler code.
function CargoChecks.Findings(stdout: string, stderr: string): { Report.Finding }
	local findings: { Report.Finding } = {}
	local seen: { [string]: boolean } = {}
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

-- The manifest owns application identity and language edition.
local function packageFields(): { [string]: unknown }
	local manifest = Serde.decode("toml", Fs.readFile("source/cargo/Cargo.toml")) :: { package: { [string]: unknown } }
	assert(type(manifest.package) == "table", "missing Cargo package")
	return manifest.package
end

function CargoChecks.Application(): string
	return Shape.Text(packageFields()["default-run"], "Cargo default-run application")
end

-- Cargo reports the actual output path; callers must not reconstruct cache layout.
function CargoChecks.Executable(stdout: string, application: string): string
	local selected: string? = nil
	for line in stdout:gmatch("[^\r\n]+") do
		local ok, raw = pcall(Serde.decode, "json", line)
		if not ok or type(raw) ~= "table" then
			continue
		end
		local artifact = raw :: { reason: string?, executable: string?, target: { name: string, kind: { string } }? }
		local target = artifact.target
		if
			artifact.reason ~= "compiler-artifact"
			or not artifact.executable
			or not target
			or target.name ~= application
			or not table.find(target.kind, "bin")
		then
			continue
		end
		assert(not selected or selected == artifact.executable, "ambiguous application artifacts")
		selected = artifact.executable
	end
	return assert(selected, `Cargo did not report an executable for {application}`)
end

-- Full native builds and selected checks share the same command definitions and compiler cache.
function CargoChecks.Arguments(operation: Operation, releaseTarget: string?, diagnostics: boolean?): { string }
	local arguments = { "--config", "source/cargo/config.toml" }
	table.insert(arguments, if operation == "format" then "fmt" else operation)
	table.insert(arguments, "--manifest-path")
	table.insert(arguments, "source/cargo/Cargo.toml")
	if operation == "format" then
		for _, argument in { "--all", "--check" } do
			table.insert(arguments, argument)
		end
		return arguments
	end
	table.insert(arguments, "--locked")
	if operation == "build" then
		table.insert(arguments, "--bin")
		table.insert(arguments, CargoChecks.Application())
	else
		table.insert(arguments, "--workspace")
	end
	if operation == "clippy" then
		table.insert(arguments, "--all-targets")
	end
	if releaseTarget and operation ~= "check" then
		table.insert(arguments, "--target")
		table.insert(arguments, releaseTarget)
	end
	if releaseTarget and operation == "build" then
		table.insert(arguments, "--release")
	end
	if diagnostics then
		table.insert(
			arguments,
			if operation == "build" then "--message-format=json-render-diagnostics" else "--message-format=json"
		)
	end
	if operation == "clippy" then
		for _, argument in { "--", "-D", "warnings" } do
			table.insert(arguments, argument)
		end
	end
	return arguments
end

-- Generated runtime includes are invisible to cargo fmt's static module traversal.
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

function CargoChecks.Execute(
	operation: Operation,
	environment: { [string]: string }?,
	releaseTarget: string?,
	diagnostics: boolean?
): Execution
	local capture = diagnostics or operation == "build"
	local options: Process.ExecutionOptions = { env = environment, stdio = if capture then "default" else "inherit" }
	if operation == "build" then
		options.stdio = { stdout = "default", stderr = "inherit" }
	end
	local execution = Process.exec("cargo", CargoChecks.Arguments(operation, releaseTarget, capture), options)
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
function CargoChecks.Checks(execute: (Operation) -> Execution): { PreflightChecks.Check }
	local checks: { PreflightChecks.Check } = {}
	local operations: { Operation } = { "format", "check", "test", "clippy" }
	for _, operation in operations do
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
	return checks
end

return CargoChecks
