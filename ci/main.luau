--!strict
-- Single public Luau dispatcher: explicitly enumerated operations only.
local Process = require("@lune/process")
local Stdio = require("@lune/stdio")
local AgentRules = require("./libraries/registry/agent-rules")

local args = Process.args
local op = args[1]

if op == "rules" then
    assert(args[3] == nil, "unexpected rules arguments")
    if args[2] == "sync" then
        AgentRules.Sync()
    elseif args[2] == "check" then
        AgentRules.Check()
    else
        error("rules expects sync or check")
    end
elseif op == "contribution-check" then
    assert(args[2] == nil, "unexpected contribution-check arguments")
    require("./validation/contributions").Run()
elseif op == "native-compat" then
    assert(args[2] == nil, "unexpected native-compat arguments")
    local result = Process.exec("node", { "--test", "ci/libraries/bootstrap/native.test.mjs" })
    Stdio.write(result.stdout)
    assert(result.ok, result.stderr)
elseif op == "repo-publish" then
    assert(args[2] == nil, "unexpected repo-publish arguments")
    require("./security/access/require-publication").Run()
    local result = Process.exec("bash", { "ci/publication/repo/publish-internal.sh" })
    assert(result.ok, result.stderr)
    Stdio.write(result.stdout)
elseif op == "release-publish" then
    assert(args[2] == nil, "unexpected release-publish arguments")
    require("./security/access/require-publication").Run()
    require("./publication/releases/publish").Run()
else
    -- Each branch retains the actual module signature instead of widening
    -- unrelated APIs into one union or casting away their differences.
    local forwarded: { string } = {}
    for index = 2, #args do
        table.insert(forwarded, args[index])
    end
    if op == "validate" then
        require("./validation").Run(function(name: string, opening: boolean)
            Stdio.write(if opening then "::group::Validate / " .. name .. "\n" else "::endgroup::\n")
        end)
    elseif op == "preflight" then
        require("./validation/preflight").Run(forwarded)
    elseif op == "template-check" then
        require("./validation/template").Run(forwarded)
    elseif op == "integration-refresh-prs" then
        require("./integration/refresh-prs").Run(forwarded)
    elseif op == "local-actions" then
        require("./integration/local-actions").Run(forwarded)
    elseif op == "configure-editor" then
        require("./integration/configure-editor").Run()
    elseif op == "integration-dispatch" then
        require("./integration/dispatch").Run()
    elseif op == "integration-gate" then
        require("./integration/gate").Run()
    elseif op == "access-resolve" then
        require("./security/access/resolve").Run()
    elseif op == "access-require-publication" then
        require("./security/access/require-publication").Run()
    elseif op == "receipts" then
        require("./security/receipts/cli").Run(forwarded)
    elseif op == "validation-gate" then
        require("./validation/gate").Run()
    elseif op == "images-build" then
        require("./fabricator/distribution/images/build").Run(forwarded)
    elseif op == "targets-build" then
        require("./fabricator/workflow").Run()
    elseif op == "project-build" then
        require("../source/build").Run(forwarded)
    elseif op == "distribution-package" then
        require("./fabricator/distribution/package").Run()
    elseif op == "release-cli" then
        require("./publication/releases/cli").Run(forwarded)
    elseif op == "release-build" then
        require("./publication/releases/build").Run()
    elseif op == "repo-build" then
        require("./publication/repo/build").Run()
    elseif op == "repo-verify" then
        require("./publication/repo/verify").Run()
    elseif op == "pages-build" then
        require("./publication/pages/build").Run()
    else
        error("unknown CI operation: " .. tostring(op), 0)
    end
end
