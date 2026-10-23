-- ci/libraries/testing/preflight-report.luau
--!strict

local PreflightReport = {}

--# Modules

local Shape = require("../registry/shape")
local Canonical = require("../bootstrap/canonical")
local Documents = require("../bootstrap/documents")

--# Types

export type Finding = {
	severity: string,
	message: string,
	file: string?,
	line: number?,
	column: number?,
	case_name: string?,
	diagnostic: unknown?,
}
export type Result = {
	check_id: string,
	kind: string,
	status: string,
	case_name: string?,
	target: string?,
	findings: { Finding },
	stdout: string?,
	stderr: string?,
}
export type Report = {
	origin: string,
	scope: string,
	observed_at: string,
	executor: { os: string, arch: string },
	results: { Result },
}

--# Helpers

local function optionalText(value: unknown, label: string): string?
	if value == nil then
		return nil
	end
	return Shape.Text(value, label)
end

local function optionalOutput(value: unknown): string?
	assert(value == nil or type(value) == "string", "expected captured output")
	return value
end

local function position(value: unknown): number?
	assert(value == nil or (type(value) == "number" and value >= 1 and value % 1 == 0), "invalid source position")
	return value
end

--# Functions

-- Report each source-policy violation as an individual file-level diagnostic.
-- Wrapped Lune exceptions may contain multiple ci/*.luau paths per line.
function PreflightReport.FailureFindings(message: string, fallback: string): { Finding }
	local findings: { Finding } = {}
	for line in message:gsub("\r\n", "\n"):gmatch("[^\n]+") do
		local file, detail = line:match(".*(ci/[%w%._/%-]+%.luau):%s*(.+)$")
		if file and detail then
			table.insert(findings, { severity = "error", message = detail, file = file, line = 1 })
		end
	end
	if #findings == 0 then
		table.insert(findings, { severity = "error", message = message, file = fallback, line = 1 })
	end
	return findings
end

function PreflightReport.Result(value: unknown): Result
	local result =
		Shape.Object(value, { "check_id", "kind", "status", "case_name", "target", "findings", "stdout", "stderr" })
	local status = Shape.Text(result.status, "status")
	assert(table.find({ "passed", "failed", "error", "unavailable" }, status), "unsupported result status")
	local kind = Shape.Text(result.kind, "check kind")
	assert(table.find({ "static", "compiler", "test" }, kind), "unsupported check kind")
	local findings: { Finding } = {}
	for _, item in Shape.Sequence(result.findings) do
		local finding =
			Shape.Object(item, { "severity", "message", "file", "line", "column", "case_name", "diagnostic" })
		local severity = Shape.Text(finding.severity, "severity")
		assert(table.find({ "error", "warning", "information" }, severity), "unsupported severity")
		assert(type(finding.message) == "string", "expected diagnostic message")
		table.insert(findings, {
			severity = severity,
			message = finding.message,
			file = optionalText(finding.file, "file"),
			line = position(finding.line),
			column = position(finding.column),
			case_name = optionalText(finding.case_name, "case"),
			diagnostic = finding.diagnostic,
		})
	end
	return {
		check_id = Shape.Text(result.check_id, "check ID"),
		kind = kind,
		status = status,
		case_name = optionalText(result.case_name, "case"),
		target = optionalText(result.target, "target"),
		findings = findings,
		stdout = optionalOutput(result.stdout),
		stderr = optionalOutput(result.stderr),
	}
end

-- Compatibility is determined by the supported fields and their shapes, never a version counter.
function PreflightReport.Read(value: unknown): Report
	local report = Shape.Object(value, { "origin", "scope", "observed_at", "executor", "results" })
	assert(report.origin == "local-preflight" and report.scope == "saved-files", "unsupported report origin or scope")
	local executor = Shape.Object(report.executor, { "os", "arch" })
	local results: { Result } = {}
	for _, raw in Shape.Sequence(report.results) do
		table.insert(results, PreflightReport.Result(raw))
	end
	return {
		origin = "local-preflight",
		scope = "saved-files",
		observed_at = Shape.Text(report.observed_at, "observation time"),
		executor = {
			os = Shape.Text(executor.os, "operating system"),
			arch = Shape.Text(executor.arch, "architecture"),
		},
		results = results,
	}
end

-- Explicit arrays preserve the report shape even when no findings exist.
function PreflightReport.Encode(report: Report): string
	local results: { Canonical.Value } = {}
	for _, result in report.results do
		local findings: { Canonical.Value } = {}
		for _, finding in result.findings do
			table.insert(findings, Documents.From(finding))
		end
		table.insert(results, Documents.Set(Documents.From(result), "findings", Canonical.Array(findings)))
	end
	return assert(Canonical.Encode(Documents.Set(Documents.From(report), "results", Canonical.Array(results)))) .. "\n"
end

return PreflightReport
