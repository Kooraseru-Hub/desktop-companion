-- libraries/operations.luau
--!strict

local Operations = {}

--# Modules

local Fs = require("@lune/fs")

--# Functions

-- Only files under ci/operations are executable. No code outside this
-- boundary is loaded from user-provided operation names.
function Operations.Resolve(args: { string }): (string, { string })
	assert(#args > 0, "missing CI operation")
	local segments = {}
	local root = "ci/operations"
	local index = 1
	while index <= #args do
		local part = args[index]
		assert(
			type(part) == "string" and part:match("^[a-z][a-z0-9%-]*$"),
			"invalid CI operation segment: " .. tostring(part)
		)
		local candidate = root .. "/" .. part
		if Fs.isFile(candidate .. ".luau") then
			table.insert(segments, part)
			index += 1
			break
		end
		assert(Fs.isDir(candidate), "unknown CI operation: " .. table.concat(args, " "))
		table.insert(segments, part)
		root = candidate
		index += 1
	end
	assert(
		#segments > 0 and Fs.isFile("ci/operations/" .. table.concat(segments, "/") .. ".luau"),
		"unknown CI operation: " .. table.concat(args, " ")
	)
	local forwarded = {}
	for i = index, #args do
		table.insert(forwarded, args[i])
	end
	return table.concat(segments, "/"), forwarded
end

function Operations.Run(args: { string })
	local path, forwarded = Operations.Resolve(args)
	-- Discovery owns the path; loading remains an explicit unknown boundary.
	local ok, loaded = pcall(require, `../ci/operations/{path}`)
	assert(ok, `failed to load operation {path}: {tostring(loaded)}`)
	assert(type(loaded) == "function", "operation must return a callable function: " .. path)
	local run = loaded :: ({ string }) -> ()
	run(forwarded)
end

return Operations
