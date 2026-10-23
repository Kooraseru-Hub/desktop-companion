-- ci/integration/github/rulesets.luau
--!strict

local Rulesets = {}

--# Modules

local Stdio = require("@lune/stdio")

local Client = require("./client")
local Definitions = require("./definitions")

--# Helpers

local function emit(message: string)
    Stdio.write(message .. "\n")
end

local function payload(declaration: Definitions.Ruleset): { [string]: unknown }
    local rules = {}
    for _, kind in declaration.rules do
        table.insert(rules, { type = kind })
    end
    return {
        name = declaration.name,
        target = declaration.target,
        enforcement = declaration.enforcement,
        conditions = {
            ref_name = { include = declaration.include, exclude = declaration.exclude },
        },
        rules = rules,
        bypass_actors = {},
    }
end

local function sameRules(actual: Client.Record, wanted: Definitions.Ruleset): boolean
    if actual.target ~= wanted.target or actual.enforcement ~= wanted.enforcement then
        return false
    end
    local conditions = Client.Object(actual.conditions)
    local ref = Client.Object(conditions.ref_name)
    local function sameStrings(value: unknown, expected: { string }): boolean
        local entries = Client.Array(value)
        if #entries ~= #expected then
            return false
        end
        for _, child in entries do
            if type(child) ~= "string" or not table.find(expected, child) then
                return false
            end
        end
        return true
    end
    if not sameStrings(ref.include, wanted.include) or not sameStrings(ref.exclude, wanted.exclude) then
        return false
    end
    local list = Client.Array(actual.rules)
    if #list ~= #wanted.rules then
        return false
    end
    for _, raw in list do
        local rule = Client.Object(raw)
        assert(type(rule.type) == "string", "invalid remote rule")
        if not table.find(wanted.rules, rule.type) then
            return false
        end
    end
    return true
end

--# Functions

function Rulesets.Run(operation: string)
    local declared = Definitions.ReadRulesets()
    if operation == "validate" then
        emit("Validated " .. #declared .. " repository rulesets")
        return
    end

    local existing = Client.Array(Client.Rest("rulesets?per_page=100"))
    assert(#existing < 100, "ruleset list may be truncated; refusing reconciliation")
    local byName: { [string]: Client.Record } = {}
    for _, raw in existing do
        local current = Client.Object(raw)
        local name = assert(current.name, "ruleset missing name")
        assert(type(name) == "string", "invalid ruleset")
        assert(byName[name] == nil, "duplicate remote ruleset name: " .. name)
        byName[name] = current
    end

    local changes = 0
    local drift = 0
    for _, definition in declared do
        local current = byName[definition.name]
        if not current then
            emit("CREATE " .. definition.target .. " ruleset " .. definition.name .. " (" .. definition.enforcement .. ")")
            changes += 1
            if operation == "apply" then
                Client.Rest("rulesets", "POST", payload(definition))
            end
        else
            local id = assert(current.id, "ruleset ID missing")
            local detail = Client.Object(Client.Rest("rulesets/" .. tostring(id)))
            if not sameRules(detail, definition) then
                -- No automatic changes to existing protections or bypass actors.
                emit("DRIFT ruleset " .. definition.name .. ": manual review required")
                drift += 1
            end
        end
    end
    emit("Rulesets: " .. changes .. " missing, " .. drift .. " drifted")
    assert(drift == 0, "rulesets differ from declared protection; refusing automatic changes")
end

return Rulesets
