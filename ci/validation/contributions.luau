-- ci/validation/contributions.luau
--!strict
-- Read-only issue/PR body contracts. Event data is untrusted text and never executed.

local Contributions = {}

--# Modules

local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Serde = require("@lune/serde")
local Stdio = require("@lune/stdio")

--# Types

type Sections = { [string]: string }
type Document = { [string]: any }

--# Helpers

local function normalize(label: string): string
    return label:lower():gsub("[%p]", " "):gsub("%s+", " "):gsub("^%s+", ""):gsub("%s+$", "")
end

-- Only actual Markdown headings form fields; fenced examples do not.
local function sections(body: string): Sections
    local result: Sections = {}
    local heading: string? = nil
    local codeFence = false
    for line in (body .. "\n"):gmatch("(.-)\n") do
        if line:match("^%s*```") or line:match("^%s*~~~") then
            codeFence = not codeFence
        elseif not codeFence then
            local title = line:match("^%s*##?#?%s+(.+)%s*$")
            if title then
                heading = normalize(title)
                result[heading] = (result[heading] or "")
            elseif heading then
                result[heading] ..= "\n" .. line
            end
        end
    end
    return result
end

local function meaningful(value: string?): boolean
    if not value then
        return false
    end
    local content = value:gsub("<!%-%-.-%-%>", ""):gsub("[%s%p]", ""):lower()
    return #content >= 3 and content ~= "tbd" and content ~= "todo" and content ~= "placeholder"
end

local function has(fields: Sections, names: { string }): boolean
    for label, value in fields do
        for _, name in names do
            if label:find(name, 1, true) and meaningful(value) then
                return true
            end
        end
    end
    return false
end

local common = {
    { "owning path", "owning paths", "owner" },
    { "acceptance criteria" },
    { "verification", "required verification" },
}

local byType: { [string]: { { string } } } = {
    bug = {
        { "observed behavior" },
        { "expected behavior" },
        { "reproduction", "evidence" },
    },
    work = {
        { "outcome", "rationale" },
        { "scope" },
    },
    audit = {
        { "classification" },
        { "evidence" },
        { "impact" },
    },
}

local function inspect(fields: Sections, requirements: { { string } }, findings: { string })
    for _, names in requirements do
        if not has(fields, names) then
            table.insert(findings, "missing or empty section: " .. table.concat(names, " / "))
        end
    end
end

--# Functions

-- Validate facts and observable acceptance without requiring byte-for-byte form text.
function Contributions.Issue(title: string, body: string): { string }
    local findings: { string } = {}
    local category = title:lower():match("^%[([a-z]+)%]")
    local required = if category then byType[category] else nil
    if not required then
        table.insert(findings, "issue title must begin with [bug], [work], or [audit]")
        return findings
    end
    local fields = sections(body)
    inspect(fields, common, findings)
    inspect(fields, required, findings)
    return findings
end

-- Check review-ready PRs; drafts may evolve until the author requests review.
function Contributions.PullRequest(title: string, body: string, draft: boolean): { string }
    local findings: { string } = {}
    if draft then
        return findings
    end
    if not meaningful(title) then
        table.insert(findings, "pull request title is empty or a placeholder")
    end
    local link = body:lower()
    if not (
        link:find("refs%s+#%d+")
        or link:find("closes%s+#%d+")
        or link:find("fixes%s+#%d+")
        or link:find("resolves%s+#%d+")
    ) then
        table.insert(findings, "reference an issue with Refs #N or Closes #N")
    end
    local fields = sections(body)
    inspect(fields, {
        { "change", "summary" },
        { "verification", "checks" },
        { "risk", "boundaries", "handoff" },
    }, findings)
    if body:find("Reason or command/output", 1, true)
        or body:find("Reason or run link", 1, true)
        or body:find("Next actor / action:", 1, true)
    then
        table.insert(findings, "replace the unchanged PR template placeholders with actual evidence or an explicit reason")
    end
    return findings
end

-- GitHub issue forms constrain UI submission; this read-only workflow additionally
-- catches malformed API submissions and PR bodies without running their contents.
function Contributions.Run()
    local path = assert(Process.env.GITHUB_EVENT_PATH, "GitHub event payload is unavailable")
    local event = Serde.decode("json", Fs.readFile(path)) :: Document
    local name = assert(Process.env.GITHUB_EVENT_NAME, "GitHub event kind is unavailable")
    local record = if name == "issues" then event.issue else event.pull_request
    assert(type(record) == "table", "expected issue or pull request event")
    local title = assert(record.title, "missing contribution title")
    local body = if type(record.body) == "string" then record.body else ""
    local findings = if name == "issues"
        then Contributions.Issue(title, body)
        elseif name == "pull_request"
            then Contributions.PullRequest(title, body, record.draft == true)
            else error("unsupported contribution event: " .. name)
    for _, finding in findings do
        Stdio.write("::error title=Contribution format::" .. finding .. "\n")
    end
    assert(#findings == 0, "contribution format does not match the tracked issue/PR contract")
    Stdio.write("Contribution format passed\n")
end

return Contributions
