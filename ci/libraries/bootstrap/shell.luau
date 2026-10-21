-- ci/libraries/bootstrap/shell.luau
--!strict

local Shell = {}

--# Modules
local Fs = require("@lune/fs")
local Process = require("@lune/process")

--# Functions

-- Windows exposes both Git Bash and the WSL bash.exe launcher. Resolving
-- "bash" from PATH can choose WSL instead of Git, failing on clean CI hosts.
-- Select Git for Windows explicitly while preserving normal Unix PATH lookup.
function Shell.Resolve(program: string): string
	if program ~= "bash" or Process.os ~= "windows" then
		return program
	end

	local roots = { "C:/Program Files", "C:/Program Files (x86)" }
	for _, key in { "ProgramFiles", "PROGRAMFILES" } do
		local root = Process.env[key]
		if root and root ~= "" then
			table.insert(roots, 1, root)
		end
	end

	for _, root in roots do
		local candidate = root:gsub("\\", "/") .. "/Git/bin/bash.exe"
		if Fs.isFile(candidate) then
			return candidate
		end
	end

	error("Git for Windows is required: could not find Git/bin/bash.exe")
end

return Shell
