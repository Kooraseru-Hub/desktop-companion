-- ci/integration/configure-editor.luau
--!strict

local ConfigureEditor = {}

--# Modules

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Process = require("@lune/process")
local Rules = require("../libraries/registry/rules")

--# Functions

function ConfigureEditor.Merge(existing: unknown, defaults: unknown): { [string | number]: unknown }
	local merged = table.clone(Rules.Entries(existing))

	for key, value in Rules.Entries(defaults) do
		assert(type(key) == "string", "invalid editor setting")

		if key:sub(1, 1) == "[" and type(value) == "table" then
			local section = table.clone(Rules.Entries(merged[key] or {}))

			for setting, selected in Rules.Entries(value) do
				section[setting] = selected
			end

			merged[key] = section
		else
			merged[key] = value
		end
	end

	return merged
end

function ConfigureEditor.Run()
	-- Workspace settings are tracked under config/; do not regenerate a root .vscode/.
	local workspace = Rules.Entries(Serde.decode("json", Fs.readFile("config/vscode/desktop-companion.code-workspace")))
	assert(type(workspace.folders) == "table" and type(workspace.settings) == "table", "invalid editor workspace")
	local executor = "build/temp/tools/act/act.exe"
	if Fs.isFile(executor) then
		local root = Process.exec("git", { "rev-parse", "--show-toplevel" })
		assert(root.ok, "cannot locate workspace for local act configuration")
		local settings = Rules.Entries(workspace.settings)
		settings["githubLocalActions.actCommand"] = '"' .. root.stdout:gsub("%s+$", "") .. "/" .. executor .. '"'
		Fs.writeFile("config/vscode/desktop-companion.code-workspace", Serde.encode("json", workspace, true) .. "\n")
	end
	-- act reads .actrc from the workspace root, not an arbitrary config/ directory.
	-- Generate a disposable local adapter from the tracked source of truth.
	local root = Process.cwd:gsub("\\", "/"):gsub("/$", "")
	Fs.writeFile(".actrc", Fs.readFile("config/docker/actrc") .. "\n--env CI_LOCAL_SOURCE_DIR=" .. root .. "\n")
end

return ConfigureEditor
