-- ci/libraries/bootstrap/inputs.luau
--!strict

local Inputs = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
-- One process-wide source selection; temporary selectors must restore the previous ref.
Inputs.ref = Process.env.CI_INPUT_REF or ""

--# Functions

-- Inventory the same saved worktree or immutable commit used by Read.
function Inputs.Files(root: string): { string }
	if Inputs.ref ~= "" and not (Process.env.ACT == "true" and Inputs.ref == Process.env.CI_TESTED_SHA) then
		local result = Process.exec("git", { "ls-tree", "-r", "--name-only", "-z", Inputs.ref, "--", root })
		assert(result.ok, "cannot inventory selected commit: " .. result.stderr)
		local files = {}
		for path in result.stdout:gmatch("[^%z]+") do
			table.insert(files, path)
		end
		return files
	end
	local files: { string } = {}
	local function visit(directory: string)
		if not Fs.isDir(directory) then
			return
		end
		local names = Fs.readDir(directory)
		table.sort(names)
		for _, name in names do
			local path = directory .. "/" .. name
			if Fs.isDir(path) then
				visit(path)
			elseif Fs.isFile(path) then
				table.insert(files, path)
			end
		end
	end
	visit(root)
	return files
end

function Inputs.Read(path: string): string

	if Inputs.ref == "" or (Process.env.ACT == "true" and Inputs.ref == Process.env.CI_TESTED_SHA) then
		return Fs.readFile(path)
	end

	local result = Process.exec("git", { "show", Inputs.ref .. ":" .. path })

	assert(result.ok, "missing selected commit input: " .. path .. "\n" .. result.stderr)

	return result.stdout
end

return Inputs
