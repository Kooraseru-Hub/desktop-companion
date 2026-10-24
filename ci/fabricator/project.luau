-- ci/fabricator/project.luau
--!strict

local Project = {}

--# Modules

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Inputs = require("../../libraries/bootstrap/inputs")
local Shape = require("@registry/shape")
local Hosts = require("@registry/hosts")

--# Functions

function Project.Combine(repository: unknown, source: unknown, discovered: { Shape.Object }?): Shape.Object
	local result = Shape.Object(repository, { "repository", "pages", "release" })
	local application = Shape.Object(source, { "build", "images", "targets", "resources" })

	result.build = if application.build == nil then {} else application.build
	result.images = if application.images == nil then { enabled = false, names = {} } else application.images
	result.targets = if application.targets == nil then {} else application.targets

	if discovered and #discovered > 0 then
		if type(result.build) ~= "table" then
			error("expected source build settings", 0)
		end
		local build = table.clone(result.build :: Shape.Object)
		if build.matrix ~= nil then
			error("host folders replace the source build matrix", 0)
		end
		build.matrix = discovered
		result.build = build
	end

	return result
end

function Project.Read(): Shape.Object
	local repository: unknown = Serde.decode("toml", Inputs.Read("config/project.toml"))
	local source: string? = nil

	if Inputs.ref == "" then
		if Fs.isFile("source/build.toml") then
			source = Fs.readFile("source/build.toml")
		end
	else
		source = Inputs.Read("source/build.toml")
	end

	local _, discovered = Hosts.Read()
	return Project.Combine(
		repository,
		if source then Serde.decode("toml", source) else {},
		if source then discovered else nil
	)
end

return Project
