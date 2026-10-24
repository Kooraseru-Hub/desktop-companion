-- libraries/testing/check-providers.luau
--!strict

local CheckProviders = {}

--# Modules

local Fs = require("@lune/fs")
local PreflightChecks = require("./preflight-checks")

--# Functions

-- Source builds and config/<tool>/checks.luau expose the same callable provider shape.
function CheckProviders.Load(): { PreflightChecks.Check }
	local checks: { PreflightChecks.Check } = {}
	local function collect(path: string)
		local load: (string) -> unknown = require
		local provider = load(`../../{path}`)
		assert(type(provider) == "table", `expected check provider: {path}`)
		local value = provider :: { [string]: unknown }
		if value.Checks == nil then
			return
		end
		assert(type(value.Checks) == "function", `provider Checks must be callable: {path}`)
		local discover = value.Checks :: () -> { PreflightChecks.Check }
		for _, check in PreflightChecks.Read(discover()) do
			table.insert(checks, check)
		end
	end
	if Fs.isFile("source/build.luau") then
		collect("source/build")
	end
	if Fs.isDir("config") then
		local names = Fs.readDir("config")
		table.sort(names)
		for _, name in names do
			if Fs.isFile(`config/{name}/checks.luau`) then
				collect(`config/{name}/checks`)
			end
		end
	end
	return checks
end

return CheckProviders
