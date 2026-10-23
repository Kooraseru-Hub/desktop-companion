-- ci/operations/rules.luau
--!strict

local AgentRules = require("../libraries/registry/agent-rules")

return function(args: { string })
    assert(args[2] == nil, "unexpected rules arguments")
    if args[1] == "sync" then
        AgentRules.Sync()
    elseif args[1] == "check" then
        AgentRules.Check()
    else
        error("rules expects sync or check")
    end
end
