-- source/packaging/resources.luau
--!strict

local Resources = {}

--# Modules

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Shape = require("@registry/shape")

--# Helpers

--- Translate a checked repository asset path to its package-relative path.
local function resourcePath(relative: string): string

	Shape.Relative(relative)
	assert(relative:sub(1, 7) == "assets/", "resource must be under assets/: " .. relative)
	return relative:sub(8)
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

	Shape.Relative(destination)
	assert(destination:sub(1, 6) == "build/", "packaged resources must stay under build/")
	local document = Shape.Object(Serde.decode("toml", Fs.readFile(root .. "/source/build.toml")), { "build", "images", "targets", "resources" })
	local declaration = Shape.Object(document.resources, { "files", "defaults" })
	local files: { [string]: { sha256: string } } = {}
	local payloads: { [string]: string } = {}

	for _, relative in Shape.Strings(declaration.files, "resource input") do
		local target = resourcePath(relative)
		local content = regularInput(root, relative)
		payloads[target] = content
		files[target] = { sha256 = Serde.hash("sha256", content) }
	end

	local defaults: { [string]: string } = {}
	local selected = declaration.defaults or {}
	assert(type(selected) == "table", "resource defaults must be an object")

	for key, value in selected do
		local name = Shape.Text(key, "resource category")
		local target = resourcePath(Shape.Text(value, "resource default"))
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

		Fs.writeFile(prepared .. "/manifest.json", Serde.encode("json", { defaults = defaults, files = files }, true) .. "\n")
		if Fs.isDir(destination) then
			Fs.move(destination, previous)
		end
		local committed, errorMessage = pcall(Fs.move, prepared, destination, false)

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
