-- ci/libraries/testing/check-providers.luau
--!strict

local CheckProviders = {}

--# Modules

local Fs = require("@lune/fs")
local PreflightChecks = require("./preflight-checks")

--# Functions

-- The conventional source build entry may expose checks; no parallel provider inventory.
function CheckProviders.Load(): { PreflightChecks.Check }
	if not Fs.isFile("source/build.luau") then
		return {}
	end
	local load: (string) -> unknown = require
	local provider = load("../../../source/build")
	assert(type(provider) == "table", "expected source build module")
	local value = provider :: { [string]: unknown }
	if value.Checks == nil then
		return {}
	end
	assert(type(value.Checks) == "function", "source build Checks must be callable")
	local discover = value.Checks :: () -> { PreflightChecks.Check }
	local checks = PreflightChecks.Read(discover())
	return checks
end

return CheckProviders
