-- ci/operations/github/labels.luau
--!strict

local Capability = require("../../integration/github/labels")

return function(args: { string })
    assert(args[2] == nil, "unexpected github labels arguments")
    local operation = args[1]
    assert(operation == "validate" or operation == "plan" or operation == "apply",
        "expected github labels validate, plan, or apply")
    Capability.Run(operation)
end
