--!strict

local Distributions = {}

local Inputs = require("../bootstrap/inputs")
local Shape = require("@registry/shape")
local Serde = require("@lune/serde")
local Rules = require("@registry/rules")

export type Image = {
	name: string,
	distro: string,
	root: string,
	runner: string,
	platform: string,
	profile: string,
	base: string,
	version: string,
	recipe: string,
	common_packages: { string },
	packages: { string },
	inventory: { string },
	probes: { { argv: { string }, code: number, stdout_contains: string? } },
}
export type Document = { images: { Image }, targets: { Shape.Object } }

-- Host folders own definitions; discovery reads data at the selected revision
-- without importing or executing code from that revision.
function Distributions.Discover(files: { string }, read: (string) -> string): Document
	local result: Document = { images = {}, targets = {} }
	local seen: { [string]: boolean } = {}
	local paths = table.clone(files)
	table.sort(paths)
	for _, path in paths do
		local host, name = path:match("^hosts/([^/]+)/distributions/([^/]+)/build%.json$")
		if not host or not name then
			continue
		end
		Shape.Relative(path)
		assert(not seen[name], `duplicate distribution identity: {name}`)
		seen[name] = true
		local definition = Shape.Object(Serde.decode("json", read(path)), { "build", "image" })
		assert(type(definition.build) == "table", `missing distribution build contract: {path}`)
		local build = table.clone(definition.build :: Shape.Object)
		assert(
			build.name == nil and build.host == nil and build.image == nil,
			"distribution identity comes from folders"
		)
		build.name, build.host, build.image = name, host, ""
		if definition.image ~= nil then
			assert(type(definition.image) == "table", `invalid distribution image: {path}`)
			local raw = Shape.Object(definition.image, {
				"distro",
				"runner",
				"platform",
				"profile",
				"base",
				"version",
				"recipe",
				"common_packages",
				"packages",
				"inventory",
				"probes",
			})
			local probes: { { argv: { string }, code: number, stdout_contains: string? } } = {}
			for _, value in Shape.Sequence(raw.probes) do
				local probe = Shape.Object(value, { "argv", "code", "stdout_contains" })
				assert(type(probe.code) == "number", "probe needs an exit code")
				local item = {
					argv = Shape.Strings(probe.argv, "probe argument"),
					code = probe.code,
					stdout_contains = if probe.stdout_contains == nil
						then nil
						else Shape.Text(probe.stdout_contains, "probe output"),
				}
				table.insert(probes, item)
			end
			local image: Image = {
				name = name,
				distro = Shape.Text(raw.distro, "distribution"),
				root = `hosts/{host}/distributions`,
				runner = Shape.Text(raw.runner, "image runner"),
				platform = Shape.Text(raw.platform, "image platform"),
				profile = Shape.Text(raw.profile, "image profile"),
				base = Shape.Text(raw.base, "base image"),
				version = Shape.Text(raw.version, "distribution version"),
				recipe = Shape.Relative(raw.recipe),
				common_packages = Shape.Strings(raw.common_packages, "common package"),
				packages = Shape.Strings(raw.packages, "package"),
				inventory = Shape.Strings(raw.inventory, "inventory argument"),
				probes = probes,
			}
			table.insert(result.images, image)
			build.image = name
		end
		table.insert(result.targets, build)
	end
	return result
end

function Distributions.Read(): Document
	return Distributions.Discover(Inputs.Files("hosts"), Inputs.Read)
end

-- Platform-specific constraints are host-owned data too. Generic validation keeps
-- ownership closed: no declaration can evade policy by naming an unknown root.
function Distributions.Validate(value: unknown)
	local document = Rules.Entries(value)
	local images = Rules.Array(document.images)
	local targets = Rules.Array(document.targets)
	local owners: { [string]: boolean } = {}
	for _, path in Inputs.Files("hosts") do
		local host = path:match("^hosts/([^/]+)/distributions/validation%.json$")
		if not host then
			continue
		end
		owners[host] = true
		local selectedImages, selectedTargets = {}, {}
		for _, image in images do
			if Rules.Entries(image).root == `hosts/{host}/distributions` then
				table.insert(selectedImages, image)
			end
		end
		for _, target in targets do
			if Rules.Entries(target).host == host then
				table.insert(selectedTargets, target)
			end
		end
		local policy = Serde.decode("json", Inputs.Read(path)) :: Rules.Document
		Rules.Validate({ images = selectedImages, targets = selectedTargets }, policy)
	end
	for _, image in images do
		local host = tostring(Rules.Entries(image).root):match("^hosts/([^/]+)/distributions$")
		assert(host and owners[host], "image has no host validation contract")
	end
	for _, target in targets do
		assert(owners[tostring(Rules.Entries(target).host)], "distribution target has no host validation contract")
	end
end

return Distributions
