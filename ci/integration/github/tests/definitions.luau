-- ci/integration/github/tests/definitions.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local Fs = require("@lune/fs")
local Definitions = require("../definitions")

--# Helpers

local function exercise(test: string): boolean
    local root = "build/debug/github-configuration-tests"
    if Fs.isDir(root) then Fs.removeDir(root) end

    local success, result = pcall(function(): boolean
        if test == "declared projects" then
            return #Definitions.ReadProjects() == 3
        elseif test == "declared rulesets" then
            return #Definitions.ReadRulesets() == 3
        elseif test == "declared labels" then
            return #Definitions.ReadLabels() == 4
        elseif test == "reject unknown project configuration" then
            Fs.writeDir(root .. "/projects/invalid")
            Fs.writeFile(root .. "/projects/invalid/project.toml", [[
title = "Invalid"
description = "Reject unknown shape"
visibility = "private"
mode = "managed"
schema_version = 1
]])
            return not pcall(function()
                Definitions.ReadProjects(root .. "/projects")
            end)
        elseif test == "reject incompatible tag rule" then
            Fs.writeDir(root .. "/rulesets/tags")
            Fs.writeDir(root .. "/rulesets/branches")
            Fs.writeFile(root .. "/rulesets/tags/example.toml", [[
name = "Invalid Tag Rule"
enforcement = "disabled"
include = ["refs/tags/v*"]
exclude = []
[rules]
required_linear_history = true
]])
            return not pcall(function()
                Definitions.ReadRulesets(root .. "/rulesets")
            end)
        elseif test == "reject duplicate label" then
            Fs.writeDir(root .. "/labels")
            for _, filename in { "a.toml", "b.toml" } do
                Fs.writeFile(root .. "/labels/" .. filename, [[
name = "a"
color = "ffffff"
description = "Duplicated"
]])
            end
            return not pcall(function()
                Definitions.ReadLabels(root .. "/labels")
            end)
        end
        error("unknown GitHub configuration test")
    end)
    if Fs.isDir(root) then Fs.removeDir(root) end
    assert(success, tostring(result))
    return result
end

--# Declaration

local definition: Test.Definition<string, boolean> = {
    Name = "GitHub configuration discovery",
    Execute = exercise,
    Cases = {
        { Name = "Project tree is valid", Input = "declared projects", Expected = true },
        { Name = "Branch and tag rulesets are valid", Input = "declared rulesets", Expected = true },
        { Name = "Label declarations are valid", Input = "declared labels", Expected = true },
        { Name = "Unknown project keys are rejected", Input = "reject unknown project configuration", Expected = true },
        { Name = "Tag-only restrictions are enforced", Input = "reject incompatible tag rule", Expected = true },
        { Name = "Duplicate labels are rejected", Input = "reject duplicate label", Expected = true },
    },
}

return Test.new(definition)
