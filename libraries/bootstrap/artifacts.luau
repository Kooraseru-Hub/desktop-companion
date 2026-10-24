--!strict

local Artifacts = {}

local Fs = require("@lune/fs")
local Serde = require("@lune/serde")
local Shape = require("@registry/shape")
local Arbor = require("@arbor")
local Preflight = require("@preflight")

type Entry = { path: string, sha256: string }
type Snapshot = { root: string, entries: { Entry }, files: { string }, failure: string? }

-- Read the manifest and inventory before checking their relationships. A malformed
-- or unavailable input must remain a finding, never a skipped integrity gate.
local function snapshot(root: string): Snapshot
    local result: Snapshot = { root = root, entries = {}, files = {} }
    local ok, failure = pcall(function()
        local raw = Serde.decode("json", Fs.readFile(`{root}/manifest.json`))
        for _, item in Shape.Sequence(raw) do
            local entry = Shape.Object(item, { "path", "sha256" })
            local parsed: Entry = { path = Shape.Relative(entry.path), sha256 = Shape.Text(entry.sha256, "artifact digest") }
            table.insert(result.entries, parsed)
        end
        local function visit(directory: string, prefix: string)
            for _, name in Fs.readDir(directory) do
                local path = prefix .. name
                if Fs.isDir(`{directory}/{name}`) then
                    visit(`{directory}/{name}`, path .. "/")
                elseif path ~= "manifest.json" then
                    table.insert(result.files, path)
                end
            end
        end
        visit(root, "")
    end)
    if not ok then result.failure = tostring(failure) end
    return result
end

-- Preflight and acceptance callers consume the same actual-output contracts.
-- Existence and content integrity are only knowable after fabrication.
function Artifacts.Check(root: string): Preflight.Check
    local input = snapshot(root)
    local rules: { Arbor.Rule<Snapshot> } = {
        { id = "manifest.shape", message = input.failure or "invalid manifest", Accept = function(value)
            return value.failure == nil
        end },
    }
    local declared: { [string]: boolean } = {}
    for index, entry in input.entries do
        local duplicate = declared[entry.path] == true
        declared[entry.path] = true
        table.insert(rules, { id = `entry.{index}.identity`, message = `duplicate or reserved artifact: {entry.path}`,
            Accept = function(_value) return not duplicate and entry.path ~= "manifest.json" end })
        table.insert(rules, { id = `entry.{index}.digest`, message = `invalid digest: {entry.path}`,
            Accept = function(_value) return #entry.sha256 == 64 and entry.sha256:match("^[a-f0-9]+$") ~= nil end })
        table.insert(rules, { id = `entry.{index}.content`, message = `missing or modified artifact: {entry.path}`,
            Accept = function(value)
                local path = `{value.root}/{entry.path}`
                return Fs.isFile(path) and Serde.hash("sha256", Fs.readFile(path)) == entry.sha256
            end })
    end
    for index, path in input.files do
        table.insert(rules, { id = `inventory.{index}`, message = `unlisted artifact: {path}`,
            Accept = function(_value) return declared[path] == true end })
    end
    return Preflight.FromRules("artifacts.integrity", input, rules)
end

function Artifacts.Verify(root: string)
    Preflight.Require({ Artifacts.Check(root) })
end

return Artifacts
