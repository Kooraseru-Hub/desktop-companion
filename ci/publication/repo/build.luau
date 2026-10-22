-- ci/publication/repo/build.luau
--!strict

local Repository = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Config = require("../../libraries/registry/config")
local Files = require("../../libraries/bootstrap/files")

--# Types

export type Publication = {
	source: string,
	repository: string,
}

--# Constants

local OUTPUT_ROOT = "build/results/repo/main"
local TEMPLATE_ROOT = "ci/publication/repo/templates"
local OPTIONAL_FILES = { "LICENSE", "CITATION.cff" }

--# Helpers

local function copyInputs(paths: { string }, outputRoot: string)
	for _, path in ipairs(paths) do
		Config.Relative(path)

		assert(Fs.isDir(path) or Fs.isFile(path), "missing publication input: " .. path)

		Files.Copy(path, outputRoot .. "/" .. path, true)
	end
end

local function copyTemplates(outputRoot: string)
	for _, name in ipairs(Fs.readDir(TEMPLATE_ROOT)) do
		Files.Copy(TEMPLATE_ROOT .. "/" .. name, outputRoot .. "/" .. name)
	end
end

local function copyOptionalFiles(outputRoot: string)
	for _, name in ipairs(OPTIONAL_FILES) do
		if Fs.isFile(name) then
			Files.Copy(name, outputRoot .. "/" .. name)
		end
	end
end

--# Functions

-- The caller supplies validated configuration and the source-run identity.
-- Tests must supply their own disposable destination; Run owns production output.
function Repository.Generate(config: Config.Config, publication: Publication, outputRoot: string): string
	assert(config.repository.enabled, "repository generation is disabled")
	Config.Relative(outputRoot)
	assert(outputRoot:sub(1, 6) == "build/", "repository output must stay under build/")

	Files.Reset(outputRoot)

	copyInputs(config.repository.include, outputRoot)
	copyTemplates(outputRoot)
	copyOptionalFiles(outputRoot)

	local metadata = Serde.encode("json", publication, true)

	Fs.writeFile(outputRoot .. "/publication.json", metadata)

	return outputRoot
end

function Repository.Identity(): Publication
	return {
		source = Process.env.GITHUB_SHA or "local",
		repository = Process.env.GITHUB_REPOSITORY or "local",
	}

end

function Repository.Run(): string
	return Repository.Generate(Config.Read(), Repository.Identity(), OUTPUT_ROOT)
end

return Repository
