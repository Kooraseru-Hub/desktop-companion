-- ci/validation/registry.luau
--!strict

local Registry = {}

--# Modules

local Test = require("../../libraries/testing/test")
local Registrations = require("../../libraries/testing/registrations")

--# Types

export type Check = Registrations.Check
export type Group = Registrations.Group

--# Functions

-- Definitions live with their implementation. Only the full runner owns evidence.
function Registry.Groups(onReport: ((Test.Report) -> ())?, localOnly: boolean?): { Group }
	return Registrations.Groups(Registrations.Read("ci", onReport, localOnly))
end

return Registry
