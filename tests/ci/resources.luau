-- tests/ci/resources.luau
--!strict

--# Modules

const Fs = require("@lune/fs")
const Serde = require("@lune/serde")
const Resources = require("../../source/packaging/resources")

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
	Fs.writeDir(root .. "/source/packaging")
	Fs.writeDir(root .. "/content/nested")
	Fs.writeFile(root .. "/content/idle.vrma", "baseline fixture")
	local declaration = root .. "/source/packaging/resources.toml"
	Fs.writeFile(
		declaration,
		'[resources]\nfiles=["content/idle.vrma"]\n[resources.defaults]\nidle="content/idle.vrma"\n'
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

preservesBaseline({ files = { "content/idle.vrma" }, valid = true })

const decodeCases: (Serde.Format, string) -> { ResourceCase } = Serde.decode
const resourceCases = decodeCases("json", Fs.readFile("tests/ci/resource-cases.json"))

for _, case in resourceCases do
	local input: Input = { files = case.files, defaults = case.defaults, valid = false }
	local success, failure = pcall(preservesBaseline, input)
	assert(success, case.name .. ": " .. tostring(failure))
	print("PASS: " .. case.name)
end
