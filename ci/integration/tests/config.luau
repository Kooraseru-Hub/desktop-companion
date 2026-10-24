-- ci/integration/tests/config.luau
--!strict

local ControlTests = {}
ControlTests.Registration = { Id = "validation.controls.tests", Group = "Access policy", Kind = "test" }

--# Modules

local Project = require("../../fabricator/project")
local Inputs = require("../../../libraries/bootstrap/inputs")
local Serde = require("@lune/serde")
local Controls = require("../config")
local Config = require("@registry/config")
local Catalogue = require("@registry/catalogue")
local Cases = require("../../../libraries/testing/cases")
local Rules = require("@registry/rules")

--# Functions

function ControlTests.Run()
	local previousValue = Controls.Read
	local success, failure = pcall(function()
		local definitions = Cases.Read("ci/validation/ruleset.json", "config.cases")
		local discovered = Project.Read()
		local baseline = Project.Combine(Serde.decode("toml", Inputs.Read("config/project.toml")), {})
		local originalBaseline = Serde.encode("json", baseline)

		for _, case in definitions.controls do
			Controls.Read = function()
				return case.inputs
			end
			Cases.Check(case.name, case.valid, function()
				local selected = Config.Validate(Controls.Apply(baseline))
				Rules.Validate({ config = selected, targets = Catalogue.Targets(selected) }, case.expected)

				if case.catalogue_valid ~= nil then
					Cases.Check(case.name, case.catalogue_valid, function()
						Catalogue.Validate(Catalogue.Read(selected))

						return true
					end)
				end

				return true
			end)

			if definitions.controls_preserve_baseline then
				assert(Serde.encode("json", baseline) == originalBaseline, "overrides mutated the baseline")
			end
		end
		-- Application selection must retain discovered implementations, not substitute template probes.
		local application = Rules.Entries(discovered.build)
		if application.matrix and #Rules.Array(application.matrix) > 0 then
			Controls.Read = function(): { [string]: string }
				return { build_targets = "All supported" }
			end
			local selected = Config.Validate(Controls.Apply(discovered))
			local expected = Rules.Array(application.matrix)
			assert(#selected.build.matrix == #expected, "application targets replaced by template catalogue")
			for index, target in selected.build.matrix do
				assert(target.name == Rules.Entries(expected[index]).name, "discovered target identity changed")
			end
			local fixture = table.clone(baseline)
			fixture.build = {
				matrix = {
					{
						name = "example-aarch64",
						host = "example",
						architecture = "aarch64",
						runner = "ubuntu-24.04",
						profile = "rust",
						compiler = "msvc",
						target = "aarch64-example-msvc",
					},
				},
			}
			Controls.Read = function(): { [string]: string }
				return { build_targets = "Example", compiler = "MSVC", architecture = "ARM64" }
			end
			local arm = Config.Validate(Controls.Apply(fixture))
			assert(
				#arm.build.matrix == 1
					and arm.build.matrix[1].host == "example"
					and arm.build.matrix[1].architecture == "aarch64",
				"selection lost folder identity"
			)

		end

	end)

	Controls.Read = previousValue

	assert(success, tostring(failure))
end

return ControlTests
