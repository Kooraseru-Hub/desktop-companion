-- ci/validation/tests/contributions.luau
--!strict

local Test = require("../../libraries/testing/test")
local Contributions = require("../contributions")

type Input = { kind: string, title: string, body: string, draft: boolean? }

local function execute(input: Input): boolean
    local findings = if input.kind == "issue"
        then Contributions.Issue(input.title, input.body)
        else Contributions.PullRequest(input.title, input.body, input.draft == true)
    return #findings == 0
end

local shared = table.concat({
    "## Owning paths", "source/app/", "",
    "## Acceptance criteria", "- [ ] Validate the behavior", "",
    "## Verification", "Run preflight and platform checks", "",
}, "\n")

local definition: Test.Definition<Input, boolean> = {
    Name = "GitHub contribution shapes",
    Execute = execute,
    Cases = {
        {
            Name = "work issue with semantic headings",
            Input = {
                kind = "issue", title = "[work] Example", draft = false,
                body = shared .. "## Outcome\nUnsupported change\n",
            },
            Expected = false,
        },
        {
            Name = "complete work issue",
            Input = {
                kind = "issue", title = "[work] Example",
                body = shared .. "## Outcome\nBuild a content boundary\n## Scope\nOnly shared application modules\n",
            },
            Expected = true,
        },
        {
            Name = "audit issue without evidence",
            Input = {
                kind = "issue", title = "[audit] Example",
                body = shared .. "## Classification\nCoverage gap\n## Impact\nUnverified Linux behavior\n",
            },
            Expected = false,
        },
        {
            Name = "complete audit issue",
            Input = {
                kind = "issue", title = "[audit] Example",
                body = shared .. "## Classification\nCoverage gap\n## Evidence\nSource did not run\n## Impact\nRuntime acceptance is missing\n",
            },
            Expected = true,
        },
        {
            Name = "unsupported title category rejected",
            Input = {
                kind = "issue", title = "Example",
                body = shared .. "## Outcome\nBuild integration\n## Scope\nApplication-only\n",
            },
            Expected = false,
        },
        {
            Name = "review-ready PR requires issue and evidence",
            Input = {
                kind = "pr", title = "Example",
                body = "## Change\nImplements a host boundary\n## Verification\nTests passed\n## Risk\nNo new authority\n",
            },
            Expected = false,
        },
        {
            Name = "partial PR with issue reference",
            Input = {
                kind = "pr", title = "Document host boundary",
                body = "Refs #42\n## Changes\nDocument lifecycle\n## Verification\nNative test unavailable on this runner\n## Boundaries\nNo authority change\n",
            },
            Expected = true,
        },
        {
            Name = "unchanged template placeholders rejected",
            Input = {
                kind = "pr", title = "Add contract",
                body = "Refs #42\n## Change\nOne contract\n## Verification\nReason or command/output\n## Risk and handoff\nNext actor / action:\n",
            },
            Expected = false,
        },
        {
            Name = "draft PR permits an incomplete body",
            Input = { kind = "pr", title = "WIP", body = "", draft = true },
            Expected = true,
        },
    },
}
return Test.new(definition)
