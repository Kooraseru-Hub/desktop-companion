-- config/luau/checks.luau
--!strict

local Luau = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local PreflightChecks = require("../../libraries/testing/preflight-checks")
local Report = require("../../libraries/testing/preflight-report")

--# Functions

-- Interpret the installed Luau analyzer's native diagnostics, not a second parser.
function Luau.Findings(output: string, lintErrors: boolean): { Report.Finding }
	local findings: { Report.Finding } = {}
	local seen: { [string]: boolean } = {}
	for line in output:gmatch("[^\r\n]+") do
		local file, row, column, category, message = line:match("^(.+)%((%d+),(%d+)%):%s*([^:]+):%s*(.*)$")
		if not file or not row or not column or not category or not message or seen[line] then
			continue
		end
		seen[line] = true
		table.insert(findings, {
			file = file:gsub("\\", "/"),
			line = tonumber(row),
			column = tonumber(column),
			severity = if category == "TypeError"
					or category == "SyntaxError"
					or lintErrors
				then "error"
				else "warning",
			message = `{category}: {message}`,
		})
	end
	return findings
end

function Luau.Checks(): { PreflightChecks.Check }
	return {
		{
			id = "luau.analyze",
			kind = "compiler",
			path = "config/luau/.luaurc",
			diagnostics = {
				watch = { "**/*.luau", "**/.luaurc", "config/luau/**" },
				tools = {
					{
						extension = "JohnnyMorganz.luau-lsp",
						path = if Process.os == "windows" then "bin/server.exe" else "bin/server",
						environment = "CI_LUAU_ANALYZER",
					},
				},
			},
			Run = function(): Report.Result
				local program = Process.env.CI_LUAU_ANALYZER or "luau-lsp"
				local available, execution = pcall(function()
					return Process.exec(program, { "--version" })
				end)
				if not available or not execution.ok then
					return {
						check_id = "luau.analyze",
						kind = "compiler",
						status = "unavailable",
						findings = {
							{
								severity = "error",
								message = "Luau analyzer unavailable. Install Luau Language Server in VS Code, install luau-lsp on PATH, or set CI_LUAU_ANALYZER.",
							},
						},
					}
				end
				-- Git supplies tracked and untracked saved inputs, honoring ignored artifacts.
				local inventory = Process.exec("git", { "ls-files", "-co", "--exclude-standard", "-z", "--", "*.luau" })
				assert(inventory.ok, `cannot discover Luau inputs: {inventory.stderr}`)
				local arguments = {
					"analyze",
					"--platform=standard",
					"--flag:LuauSolverV2=true",
					`--base-luaurc={Process.cwd:gsub("[/\\]+$", "")}/config/luau/.luaurc`,
					"--settings=config/luau/luau-lsp/settings.json",
				}
				local inputs = 0
				for file in inventory.stdout:gmatch("[^%z]+") do
					-- Rules contain illustrative snippets; declarations are loaded through aliases.
					if file:sub(1, 6) == "rules/" or file:match("%.d%.luau$") or not Fs.isFile(file) then
						continue
					end
					table.insert(arguments, file)
					inputs += 1
				end
				assert(inputs > 0, "no saved Luau inputs discovered")
				local result = Process.exec(program, arguments)
				local configuration =
					Serde.decode("json", Fs.readFile("config/luau/.luaurc")) :: { lintErrors: boolean? }
				local findings = Luau.Findings(result.stdout .. "\n" .. result.stderr, configuration.lintErrors == true)
				if not result.ok and #findings == 0 then
					table.insert(findings, { severity = "error", message = result.stderr .. result.stdout })
				end
				return {
					check_id = "luau.analyze",
					kind = "compiler",
					status = if result.ok then "passed" else "failed",
					findings = findings,
					stdout = result.stdout,
					stderr = result.stderr,
				}
			end,
		},
	}
end

return Luau
