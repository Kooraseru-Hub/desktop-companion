-- ci/fabricator/images.luau
--!strict

local Images = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Config = require("@registry/config")
local Catalogue = require("@registry/catalogue")

--# Types

type ProbeResult = { argv: { string }, stdout: string, stderr: string }

--# Helpers

local function execute(arguments: { string })
	local result = Process.exec("docker", arguments, { stdio = "inherit" })
	if not result.ok then
		error("Docker image operation failed", 0)
	end
end

local function exportRecipes(image: Catalogue.Image): string
	local ref = Process.env.CI_INPUT_REF
	if not ref or ref == "" or (Process.env.ACT == "true" and ref == Process.env.CI_TESTED_SHA) then
		return image.root
	end

	local root = `build/temp/work/image-input/{ref}`
	local recipes = image.root

	Fs.writeDir(root)

	local archive =
		Process.exec("git", { "archive", "--format=tar", "--output=build/temp/work/image-source.tar", ref, recipes })
	if not archive.ok then
		error("cannot export selected image recipes", 0)
	end

	local extracted = Process.exec("tar", { "-xf", "build/temp/work/image-source.tar", "-C", root })
	if not extracted.ok then
		error("cannot extract selected image recipes", 0)
	end

	return `{root}/{recipes}`
end

local function buildImage(image: Catalogue.Image, root: string, tag: string)
	local packages = table.clone(image.common_packages)
	for _, package in image.packages do
		table.insert(packages, package)
	end
	local repoUrl = `{Process.env.GITHUB_SERVER_URL or "https://github.com"}/{Process.env.GITHUB_REPOSITORY or ""}`
	local revision = Process.env.GITHUB_SHA or ""
	execute({
		"build",
		"--platform",
		image.platform,
		"--file",
		`{root}/{image.recipe}`,
		"--build-arg",
		`BASE_IMAGE={image.base}`,
		"--build-arg",
		`PACKAGES={table.concat(packages, " ")}`,
		"--label",
		`org.opencontainers.image.source={repoUrl}`,
		"--label",
		`org.opencontainers.image.revision={revision}`,
		"--tag",
		tag,
		root,
	})
end

local function recordInventory(image: Catalogue.Image, tag: string, output: string)
	local arguments = { "run", "--rm", "--platform", image.platform, tag }
	for _, argument in ipairs(image.inventory) do
		table.insert(arguments, argument)
	end

	local inventory = Process.exec("docker", arguments)
	if not inventory.ok then
		error("could not record installed package versions", 0)
	end

	Fs.writeFile(`{output}/versions.txt`, inventory.stdout)
end

local function runProbes(image: Catalogue.Image, tag: string): { ProbeResult }
	local results = {}

	for _, probe in ipairs(image.probes) do
		local arguments = { "run", "--rm", "--platform", image.platform, tag }
		for _, argument in ipairs(probe.argv) do
			table.insert(arguments, argument)
		end

		local result = Process.exec("docker", arguments)
		if result.code ~= probe.code then
			error("image toolchain probe failed", 0)
		end

		table.insert(results, { argv = probe.argv, stdout = result.stdout, stderr = result.stderr })
	end

	return results
end

local function exportImage(image: Catalogue.Image, tag: string, output: string, probes: { ProbeResult })
	local inspection = Process.exec("docker", { "image", "inspect", tag, "--format", "{{json .}}" })
	if not inspection.ok then
		error("cannot inspect exported image identity", 0)
	end

	local inspected = Serde.decode("json", inspection.stdout) :: { Id: string, Os: string, Architecture: string }
	if `{inspected.Os}/{inspected.Architecture}` ~= image.platform then
		error("exported image platform mismatch", 0)
	end

	local record = {
		name = image.name,
		id = inspected.Id,
		os = inspected.Os,
		architecture = inspected.Architecture,
		tag = tag,
		platform = image.platform,
		base = image.base,
		profile = image.profile,
		version = image.version,
		probes = probes,
	}

	Fs.writeFile(`{output}/image.json`, Serde.encode("json", record, true))
	execute({ "save", "--output", `{output}/image.tar`, tag })
end

--# Functions

function Images.Run(provided: { string }?)
	local args = provided or Process.args
	local config = Config.Read()
	local name = args[1]
	if not name then
		error("missing image name", 0)
	end

	local image = Catalogue.Image(name)
	if not (config.images.enabled and table.find(config.images.names, image.name)) then
		error("image generation is not selected", 0)
	end

	local identity = Process.env.CI_IMAGE_ID or "generated"
	if not identity:match("^[a-z0-9%-]+$") then
		error("invalid image identity", 0)
	end

	local root = exportRecipes(image)
	local output = `build/results/builds/images/{image.name}`
	local tag = `template-ci/{image.name}:{identity}`

	Fs.writeDir(output)
	buildImage(image, root, tag)
	recordInventory(image, tag, output)

	local probes = runProbes(image, tag)
	exportImage(image, tag, output, probes)
end

return Images
