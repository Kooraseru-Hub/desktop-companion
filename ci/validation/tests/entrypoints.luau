-- ci/validation/tests/entrypoints.luau
--!strict

local Test = require("../../libraries/testing/test")

--# Modules

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Cases = require("../../libraries/testing/cases")
local Workflows = require("../workflows")

--# Types

type Input = { kind: string, changes: Cases.Patch }

--# Helpers

local function evaluate(input: Input): boolean
    local pr = Serde.decode("yaml", Fs.readFile(".github/workflows/ci.yml"))
    local source = Serde.decode("yaml", Fs.readFile(".github/workflows/source.yml"))
    local manual = Serde.decode("yaml", Fs.readFile(".github/workflows/build.yml"))
    if input.kind == "pr" then
        local candidate = Cases.Apply(pr, input.changes)
        return pcall(function()
            Workflows.CheckPRBoundaries(candidate)
        end)
    elseif input.kind == "source" then
        local candidate = Cases.Apply(source, input.changes)
        return pcall(function()
            Workflows.CheckEntrypoints(candidate, manual)
        end)
    elseif input.kind == "manual" then
        local candidate = Cases.Apply(manual, input.changes)
        return pcall(function()
            Workflows.CheckEntrypoints(source, candidate)
        end)
    elseif input.kind == "receipt" or input.kind == "receipt-stale" then
        local client = Fs.readFile("ci/security/receipts/cli.luau")
        if input.kind == "receipt-stale" then
            client = client:gsub("build%.yml/dispatches", "ci.yml/dispatches")
        end
        return pcall(Workflows.CheckReceiptDispatch, client, ".github/workflows/build.yml")
    end
    error("unknown workflow boundary case")
end

--# Declaration

local definition: Test.Definition<Input, boolean> = {
    Name = "Event-specific workflow boundaries",
    Execute = evaluate,
    Cases = {
        { Name = "PR required checks and receipt boundary", Input = { kind = "pr", changes = {} }, Expected = true },
        { Name = "Source and manual entrypoints", Input = { kind = "source", changes = {} }, Expected = true },
        { Name = "Admin receipts dispatch the manual workflow", Input = { kind = "receipt", changes = {} }, Expected = true },
        { Name = "Admin receipts cannot dispatch the PR gate", Input = { kind = "receipt-stale", changes = {} }, Expected = false },
        {
            Name = "PR gate cannot omit compatibility",
            Input = { kind = "pr", changes = { patch = { ["jobs.gate.needs"] = { "preflight", "validate" } } } },
            Expected = false,
        },
        {
            Name = "PR gate cannot omit accepted receipts",
            Input = { kind = "pr", changes = { patch = { ["jobs.gate.steps"] = {} } } },
            Expected = false,
        },
        {
            Name = "Untrusted checks cannot request write permissions",
            Input = { kind = "pr", changes = { patch = { ["jobs.preflight.permissions"] = { contents = "write" } } } },
            Expected = false,
        },
        {
            Name = "Source must delegate to shared pipeline",
            Input = { kind = "source", changes = { patch = { ["jobs.pipeline.uses"] = "./.github/workflows/ci.yml" } } },
            Expected = false,
        },
        {
            Name = "Manual dispatch must delegate to shared pipeline",
            Input = { kind = "manual", changes = { remove = { "jobs.pipeline" } } },
            Expected = false,
        },
    },
}

return Test.new(definition)
