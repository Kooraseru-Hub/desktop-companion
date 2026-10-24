-- ci/integration/local-actions.luau
--!strict

local LocalActions = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Task = require("@lune/task")
local Datetime = require("@lune/datetime")
local Stdio = require("@lune/stdio")
local Rules = require("@registry/rules")
local Editor = require("./configure-editor")
local Workflows = require("@registry/workflows")

--# Functions

function LocalActions.Request(operation: string, workflow: string?): string

	assert(
		operation == "status" or operation == "start" or operation == "diagnostics",
		"expected status, start or diagnostics"
	)
	local root = "build/temp/runtime/local-actions/"
	assert(
		Fs.isFile(root .. "session.json"),
		"Local Actions Command Bridge is not active. The GitHub Local Actions sidebar is a separate extension. "
			.. "Run: python ci/integration/editor-bridge/install.py ; then use Developer: Reload Window in VS Code "
			.. "with this repository open as a trusted workspace."
	)
	local session =
		Serde.decode("json", Fs.readFile(root .. "session.json")) :: { token: string, workspaceFile: string? }
	local id = Serde.hash("sha256", Datetime.now():toIsoDate() .. tostring(math.random())):sub(1, 32)
	local path = root .. id
	local request: { [string]: unknown } = { token = session.token, operation = operation }
	if operation == "start" then
		local _, workspace = Editor.Workspace(session.workspaceFile)
		local command = Rules.Entries(workspace.settings)["githubLocalActions.actCommand"]
		if type(command) == "string" then
			local executable = command:match('^"(.*)"$') or command
			if executable:find("/", 1, true) or executable:find("\\", 1, true) then
				assert(
					Fs.isFile(executable),
					"Configured Local Actions executor is missing: "
						.. executable
						.. ". Build it using ci/integration/executor/README.md, then retry."
				)
			end
		end
		local file = workflow or assert(Workflows.Read().manual.path:match("([^/]+)$"))
		assert(file:match("^[%w%-]+%.ya?ml$"), "expected a workflow filename")
		local source = Fs.readFile(".github/workflows/" .. file)
		request.workflow = file
		request.source = source
		request.definition = Serde.decode("yaml", source)
	end
	Fs.writeFile(path .. ".tmp", Serde.encode("json", request))
	Fs.move(path .. ".tmp", path .. ".request.json")

	for _ = 1, 150 do
		if Fs.isFile(path .. ".response.json") then
			local bytes = Fs.readFile(path .. ".response.json")
			local response = Serde.decode("json", bytes) :: { ok: boolean, error: string? }
			Fs.removeFile(path .. ".request.json")
			Fs.removeFile(path .. ".response.json")
			assert(response.ok, response.error or "extension command failed")
			return bytes
		end
		Task.wait(0.1)
	end

	-- Remove unread requests; an already accepted extension command may still complete.
	Fs.removeFile(path .. ".request.json")
	error(
		"Local Actions bridge timed out; query status before retrying because the extension may already have accepted the command"
	)
end

function LocalActions.Run(provided: { string }?)
	local args = provided or Process.args

	Stdio.write(LocalActions.Request(args[1] or "status", args[2]) .. "\n")
end

return LocalActions
