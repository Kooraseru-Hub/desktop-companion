-- ci/publication/releases/validate.luau
--!strict

local ValidateReleases = {}
ValidateReleases.Registration = { Id = "validation.releases", Group = "Configuration", Kind = "static" }

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Inputs = require("../../../libraries/bootstrap/inputs")
local Versions = require("./versions")

--# Functions

function ValidateReleases.Check(reference: string?)
	local previousValue = Inputs.ref
	local success, failure = pcall(function()
		-- Inspect proposed configuration as data using the trusted controller parser.
		Inputs.ref = reference or ""
		local document = Serde.decode("toml", Inputs.Read("ci/publication/releases/versions.toml"))
		local source = Process.exec("git", { "rev-parse", "HEAD" })

		assert(source.ok, "cannot resolve trusted source controller")

		for _, release in Versions.Validate(document, (source.stdout:gsub("%s+$", ""))) do
			if release.notes then
				Inputs.Read(release.notes)
			end
		end
		return { versions = document, source_tip = source.stdout:gsub("%s+$", "") }
	end)

	Inputs.ref = previousValue

	assert(success, tostring(failure))
	return failure
end

function ValidateReleases.Run()
	local record = ValidateReleases.Check(Process.env.CI_TESTED_SHA or Inputs.ref)
	Fs.writeDir("build/temp/work/releases")
	Fs.writeFile("build/temp/work/releases/validation.json", Serde.encode("json", record))
end

function ValidateReleases.LocalRun()
	ValidateReleases.Check("")
end

return ValidateReleases
