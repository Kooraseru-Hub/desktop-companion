-- source/packaging/tests/resources.luau
--!strict

const Test = require("../../../libraries/testing/test")

--# Modules

const Fs = require("@lune/fs")
const Serde = require("@lune/serde")
const Resources = require("../resources")

--# Types

type Manifest = { defaults: { [string]: string }, files: { [string]: { sha256: string } } }
type ResourceCase = { name: string, files: { string }, defaults: { [string]: string } }
type Input = { files: { string }, defaults: { [string]: string }?, valid: boolean? }

--# Helpers

--- Verify that invalid resource updates preserve the staged package and its manifest.
local function preservesBaseline(input: Input): boolean

	local root = "build/temp/tests/source-resources"
	if Fs.isDir(root) then
		Fs.removeDir(root)
	end
	Fs.writeDir(root .. "/source")
	Fs.writeDir(root .. "/assets/nested")
	Fs.writeFile(root .. "/assets/idle.vrma", "baseline fixture")
	local declaration = root .. "/source/build.toml"
	Fs.writeFile(
		declaration,
		'[resources]\nfiles=["assets/idle.vrma"]\n[resources.defaults]\nidle="assets/idle.vrma"\n'
	)
	local destination = root .. "/distribution/resources"
	local decodeManifest: (Serde.Format, string) -> Manifest = Serde.decode
	local success, failure = pcall(function()
		Resources.Stage(root, destination)
		local expected = Fs.readFile(destination .. "/manifest.json")
		local manifest = decodeManifest("json", expected)
		assert(manifest.defaults.idle == "idle.vrma", "default identity changed")
		assert(
			manifest.files["idle.vrma"].sha256 == Serde.hash("sha256", "baseline fixture"),
			"resource digest differs"
		)
		Fs.writeFile(
			declaration,
			Serde.encode("toml", { resources = { files = input.files, defaults = input.defaults } })
		)

		-- A valid declaration without defaults must replace the package and leave the defaults empty.
		if input.valid then
			Resources.Stage(root, destination)
			local replacement = decodeManifest("json", Fs.readFile(destination .. "/manifest.json"))
			assert(next(replacement.defaults) == nil, "omitted defaults must remain unset")
			return
		end

		-- A rejected declaration must leave both the previous manifest and payload intact.
		assert(not pcall(Resources.Stage, root, destination), "invalid resource declaration was accepted")
		assert(Fs.readFile(destination .. "/manifest.json") == expected, "failed replacement changed the baseline")
		assert(Fs.readFile(destination .. "/idle.vrma") == "baseline fixture", "failed replacement changed the payload")
	end)
	Fs.removeDir(root)
	assert(success, tostring(failure))
	return true
end

--# Declaration

const cases: { Test.Case<Input, boolean> } = {}
table.insert(
	cases,
	{
		Name = "Factory defaults are optional",
		Input = { files = { "assets/idle.vrma" }, valid = true },
		Expected = true,
	}
)

const decodeCases: (Serde.Format, string) -> { ResourceCase } = Serde.decode
const resourceCases = decodeCases("json", Fs.readFile("source/packaging/tests/resource-cases.json"))

for _, case in resourceCases do
	table.insert(cases, { Name = case.name, Input = { files = case.files, defaults = case.defaults }, Expected = true })
end

return Test.new({
	Registration = { Id = "validation.resources.tests", Group = "Resources", Kind = "test" },
	Name = "Packaged resource replacement",
	Execute = preservesBaseline,
	Cases = cases,
})
