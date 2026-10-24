-- ci/integration/configure-editor.luau
--!strict

local ConfigureEditor = {}

--# Modules

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Process = require("@lune/process")
local Rules = require("@registry/rules")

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

-- The active producer may supply a workspace path; otherwise discover the one
-- conforming child under the editor configuration owner, independent of basename.
function ConfigureEditor.DiscoverWorkspace(
	candidates: { string },
	read: (string) -> string
): (string, { [string | number]: unknown })
	assert(#candidates == 1, "missing or ambiguous editor workspace; pass the active workspace path")
	local path = candidates[1]
	local document = Rules.Entries(Serde.decode("json", read(path)))
	assert(type(document.folders) == "table" and type(document.settings) == "table", "invalid editor workspace shape")
	return path, document
end

function ConfigureEditor.Workspace(selected: string?): (string, { [string | number]: unknown })
	local candidates: { string } = {}
	if selected then
		table.insert(candidates, selected)
	else
		for _, name in Fs.readDir("config/vscode") do
			if name:match("%.code%-workspace$") then
				table.insert(candidates, `config/vscode/{name}`)
			end
		end
	end
	return ConfigureEditor.DiscoverWorkspace(candidates, Fs.readFile)
end

function ConfigureEditor.DiscoverExecutor(
	root: string,
	children: { string },
	read: (string) -> string,
	probe: (string) -> Process.Execution
): string?
	local selected: string? = nil
	for _, name in children do
		assert(name ~= "." and name ~= ".." and not name:find("[/\\:]"), "executor child escaped its owner")
		local path = `{root}/{name}`
		local bytes = read(path)
		if bytes:sub(1, 2) ~= "MZ" and bytes:sub(1, 4) ~= "\127ELF" then
			continue
		end
		local ok, result = pcall(probe, path)
		if not ok or not result.ok or not result.stdout:match("^act version %S+") then
			continue
		end
		assert(not selected, "ambiguous Local Actions executor outputs")
		selected = path
	end
	return selected
end

function ConfigureEditor.Executor(directory: string?): string?
	local root = directory or "build/temp/tools/act"
	if not Fs.isDir(root) then
		return nil
	end
	local files = {}
	for _, name in Fs.readDir(root) do
		if Fs.isFile(`{root}/{name}`) then
			table.insert(files, name)
		end
	end
	return ConfigureEditor.DiscoverExecutor(root, files, Fs.readFile, function(path)
		return Process.exec(path, { "--version" })
	end)
end

function ConfigureEditor.Run()
	local path, workspace = ConfigureEditor.Workspace()
	local executor = ConfigureEditor.Executor()
	local settings = Rules.Entries(workspace.settings)
	if executor then
		local root = Process.exec("git", { "rev-parse", "--show-toplevel" })
		assert(root.ok, "cannot locate workspace for local act configuration")
		settings["githubLocalActions.actCommand"] = `"{root.stdout:gsub("%s+$", "")}/{executor}"`
	else
		-- Do not leave tracked settings pointing at removed disposable output.
		settings["githubLocalActions.actCommand"] = nil
	end
	Fs.writeFile(path, Serde.encode("json", workspace, true) .. "\n")
	-- act reads .actrc from the workspace root, not an arbitrary config/ directory.
	-- Generate a disposable local adapter from the tracked source of truth.
	local root = Process.cwd:gsub("\\", "/"):gsub("/$", "")
	Fs.writeFile(".actrc", Fs.readFile("config/docker/actrc") .. "\n--env CI_LOCAL_SOURCE_DIR=" .. root .. "\n")
end

return ConfigureEditor
