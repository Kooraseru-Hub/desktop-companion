-- ci/validation/tests/catalogue.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local Cases = require("../../../libraries/testing/cases")
local Catalogue = require("@registry/catalogue")
local Config = require("@registry/config")

--# Data

local inventory = Catalogue.Read(Config.Read())
local selectedImage = assert(inventory.images[1], "catalogue fixture needs an image")
local selectedTarget = assert(inventory.targets[1], "catalogue fixture needs a target")
local nativeName: string? = nil
for _, target in inventory.targets do
	if target.image == nil or target.image == "" then
		nativeName = target.name
		break
	end
end

local baseline: Cases.Patch = {
	["patch"] = {
		["config.build.matrix"] = {},
		["config.build.targets"] = {
			selectedImage.name,
		},
		["config.images.names"] = {
			selectedImage.name,
		},
		["config.images.enabled"] = true,
	},
}

--# Helpers

local function validate(input: Cases.Patch): boolean
	return (
		pcall(function()
			Catalogue.Validate(Cases.Apply(Cases.Apply(Catalogue.Read(Config.Read()), baseline), input))
		end)
	)
end

--# Declaration

local definition: Test.Definition<Cases.Patch, boolean> = {
	Registration = { Id = "validation.catalogue.tests", Group = "Configuration", Kind = "test" },
	Name = "Catalogue",
	Execute = validate,
	Cases = {
		{
			["Name"] = "baseline",
			["Input"] = {},
			["Expected"] = true,
		},
		{
			["Name"] = "unknown image",
			["Input"] = {
				["patch"] = {
					["config.images.names"] = {
						"missing",
					},
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "unknown target",
			["Input"] = {
				["patch"] = {
					["config.build.targets"] = {
						"missing",
					},
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "missing selected image",
			["Input"] = {
				["patch"] = {
					["config.images.names"] = {},
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "image jobs disabled",
			["Input"] = {
				["patch"] = {
					["config.images.enabled"] = false,
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "duplicate image",
			["Input"] = {
				["patch"] = {
					["images"] = {},
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "native only without images",
			["Input"] = {
				["patch"] = {
					["config.build.targets"] = {
						assert(nativeName),
					},
					["config.images.names"] = {},
					["config.images.enabled"] = false,
				},
			},
			["Expected"] = true,
		},
		{
			["Name"] = "invalid platform",
			["Input"] = {
				["patch"] = {
					["images.1.platform"] = "linux/mips",
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "invalid package expression",
			["Input"] = {
				["patch"] = {
					["images.1.packages"] = {
						"gcc; exit 0",
					},
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "unmatched runner architecture",
			["Input"] = {
				["patch"] = {
					["images.1.runner"] = if selectedImage.runner == "ubuntu-24.04-arm"
						then "ubuntu-24.04"
						else "ubuntu-24.04-arm",
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "missing base digest",
			["Input"] = {
				["patch"] = {
					["images.1.base"] = "alpine:latest",
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "escaping recipe",
			["Input"] = {
				["patch"] = {
					["images.1.recipe"] = "linux/../../Dockerfile",
				},
			},
			["Expected"] = false,
		},
		{
			["Name"] = "target image mismatch",
			["Input"] = {
				["patch"] = {
					["targets.1.profile"] = if selectedTarget.profile == "clang" then "gcc" else "clang",
				},
			},
			["Expected"] = false,
		},
	},
}

return Test.new(definition)
