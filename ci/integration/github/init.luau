-- ci/integration/github/init.luau
--!strict

local GitHubConfiguration = {}

--# Modules

local Labels = require("@self/labels")
local Projects = require("@self/projects")
local Rulesets = require("@self/rulesets")

--# Functions

function GitHubConfiguration.Run(args: { string })
    local capability, operation = args[1], args[2]
    assert(args[3] == nil, "unexpected github capability arguments")
    assert(operation == "validate" or operation == "plan" or operation == "apply" or (capability == "projects" and operation == "event"),
        "expected validate, plan, or apply")
    if capability == "labels" then
        Labels.Run(operation)
    elseif capability == "rulesets" then
        Rulesets.Run(operation)
    elseif capability == "projects" then
        Projects.Run(operation)
    else
        error("unknown GitHub capability: " .. tostring(capability))
    end
end

return GitHubConfiguration
