-- source/packaging/resources.luau
--!strict

local Resources = {}

--# Modules

const Fs = require("@lune/fs")
const Serde = require("@lune/serde")

--# Types

type JsonValue = string | number | boolean | { [string]: JsonValue } | { JsonValue }
type JsonObject = { [string]: JsonValue }

--# Helpers

--- Validate that a decoded value is a table containing only the allowed string keys.
local function object(value: JsonValue, fields: { string }): JsonObject
	assert(type(value) == "table", "expected an object")
	local result: JsonObject = {}

	for key, child in value do
		assert(type(key) == "string" and table.find(fields, key), "unexpected field: " .. tostring(key))
		result[key] = child
	end

	return result
end

--- Validate that a decoded value is a nonempty string without control characters.
local function text(value: JsonValue, label: string): string
	assert(type(value) == "string" and value:match("%S"), "expected nonempty " .. label)
	assert(not value:find("%c"), "control character in " .. label)

	return value
end

--- Validate that a decoded value is a contiguous 1-based array.
local function sequence(value: JsonValue): { JsonValue }
	assert(type(value) == "table", "expected an array")
	local result: { JsonValue } = {}
	local indexed: { [number]: JsonValue } = {}
	local count = 0

	for key, item in value do
		assert(type(key) == "number" and key >= 1 and key % 1 == 0, "expected an array index")
		indexed[key] = item
		count += 1
	end

	for index = 1, count do
		local item = indexed[index]
		assert(item ~= nil, "sparse array")
		table.insert(result, item)
	end

	return result
end

--- Validate that a decoded value is an array of unique nonempty strings.
local function strings(value: JsonValue, label: string): { string }
	local result: { string } = {}
	local seen: { [string]: boolean } = {}

	for _, item in sequence(value) do
		local entry = text(item, label)
		assert(not seen[entry], "duplicate " .. label .. ": " .. entry)
		seen[entry] = true
		table.insert(result, entry)
	end

	return result
end

--- Validate that a decoded value is a safe repository-relative POSIX path.
local function checkedPath(value: JsonValue): string
	local path = text(value, "relative path")
	assert(not path:find("[\\:%z]") and path:sub(1, 1) ~= "/", "invalid relative path: " .. path)

	for _, part in path:split("/") do
		assert(part ~= "" and part ~= "." and part ~= "..", "invalid path segment: " .. path)
	end

	return path
end

--- Translate a checked repository content path to its package-relative path.
local function resourcePath(relative: string): string

	checkedPath(relative)
	assert(relative:sub(1, 8) == "content/", "resource must be under content/: " .. relative)
	return relative:sub(9)
end

--- Read an asset only after rejecting symlinks along its path.
local function regularInput(root: string, relative: string): string

	local path = root

	for _, part in relative:split("/") do
		path ..= "/" .. part
		local metadata = Fs.metadata(path)
		assert(metadata.kind ~= "symlink", "resource input cannot traverse a symbolic link: " .. relative)
	end

	assert(Fs.metadata(path).kind == "file", "resource must be a regular file: " .. relative)
	return Fs.readFile(path)
end

--# Functions

-- Validate and collect every input before replacing a previous packaged baseline.
-- Outputs are disposable build artifacts, never a user's Workshop directory.
--- Verify factory inputs and stage a new package with rollback on replacement failure.
function Resources.Stage(root: string, destination: string)

	checkedPath(destination)
	assert(destination:sub(1, 6) == "build/", "packaged resources must stay under build/")
	local decodeToml: (Serde.Format, string) -> JsonValue = Serde.decode
	local document = object(decodeToml("toml", Fs.readFile(root .. "/source/packaging/resources.toml")), { "resources" })
	local declaration = object(document.resources, { "files", "defaults" })
	local files: { [string]: { sha256: string } } = {}
	local payloads: { [string]: string } = {}

	-- Read and hash every declared asset before writing any package output.
	for _, relative in strings(declaration.files, "resource input") do
		local target = resourcePath(relative)
		local content = regularInput(root, relative)
		payloads[target] = content
		files[target] = { sha256 = Serde.hash("sha256", content) }
	end

	-- Allow the resource declaration to omit category defaults.
	local defaults: { [string]: string } = {}
	local selected = declaration.defaults or {}
	assert(type(selected) == "table", "resource defaults must be an object")

	-- Resolve each default against the validated asset list.
	for key, value in selected do
		local name = text(key, "resource category")
		local target = resourcePath(text(value, "resource default"))
		assert(files[target], "default is not a declared resource: " .. target)
		defaults[name] = target
	end

	-- Unique sibling directories keep preparation and rollback on one filesystem.
	local nonce = Serde.hash("sha256", tostring(os.clock()) .. tostring(math.random())):sub(1, 16)
	local prepared, previous = destination .. ".prepared-" .. nonce, destination .. ".previous-" .. nonce
	Fs.writeDir(prepared)
	local success, failure = pcall(function()
		for relative, content in payloads do
			local path = prepared .. "/" .. relative
			Fs.writeDir(assert(path:match("^(.*)/[^/]+$")))
			Fs.writeFile(path, content)
		end

		-- Finish the manifest before moving the current package aside.
		Fs.writeFile(prepared .. "/manifest.json", Serde.encode("json", { defaults = defaults, files = files }, true) .. "\n")
		if Fs.isDir(destination) then
			Fs.move(destination, previous)
		end
		local committed, errorMessage = pcall(Fs.move, prepared, destination, false)

		-- Restore the previous package if moving the prepared directory into place fails.
		if not committed then
			if Fs.isDir(previous) then
				Fs.move(previous, destination)
			end
			error(errorMessage)
		end
	end)
	if Fs.isDir(prepared) then
		Fs.removeDir(prepared)
	end
	assert(success, tostring(failure))
	if Fs.isDir(previous) then
		Fs.removeDir(previous)
	end
end

return Resources
