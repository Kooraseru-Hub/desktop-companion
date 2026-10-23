-- source/cargo/checks.luau
--!strict

local CargoChecks = {}

--# Modules

local Process = require("@lune/process")
local Inputs = require("../../ci/libraries/bootstrap/inputs")
local Serde = require("@lune/serde")
local Report = require("../../ci/libraries/testing/preflight-report")
local PreflightChecks = require("../../ci/libraries/testing/preflight-checks")

--# Types

export type Operation = "format" | "check" | "test" | "clippy" | "build"
export type Execution = { ok: boolean, code: number, stdout: string, stderr: string }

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
			path = directory .. "/" .. path
		end
	end
	return path
end

--# Functions

-- Retain Cargo's original diagnostic payload, including every span and compiler code.
function CargoChecks.Findings(stdout: string, stderr: string): { Report.Finding }
	local findings: { Report.Finding } = {}
	for line in stdout:gmatch("[^\r\n]+") do
		local ok, event = pcall(decodeEvent, line)
		if ok and type(event) == "table" and event.reason == "compiler-message" then
			local diagnostic = assert(event.message, "missing Cargo diagnostic")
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
		table.insert(arguments, "desktop-companion")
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
		table.insert(arguments, "--message-format=json")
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
	local arguments = { "--edition", "2024", "--check" }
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
	local options: Process.ExecutionOptions =
		{ env = environment, stdio = if diagnostics then "default" else "inherit" }
	local result = Process.exec("cargo", CargoChecks.Arguments(operation, releaseTarget, diagnostics), options)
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
		local id = "rust." .. operation
		local kind = if operation == "format" then "static" elseif operation == "test" then "test" else "compiler"
		table.insert(checks, {
			id = id,
			kind = kind,
			path = "source/cargo/Cargo.toml",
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
	return checks
end

return CargoChecks
