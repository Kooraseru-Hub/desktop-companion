-- ci/operations/github/rulesets.luau
--!strict

local Capability = require("../../integration/github/rulesets")

return function(args: { string })
    assert(args[2] == nil, "unexpected github rulesets arguments")
    local operation = args[1]
    assert(operation == "validate" or operation == "plan" or operation == "apply",
        "expected github rulesets validate, plan, or apply")
    Capability.Run(operation)
end
