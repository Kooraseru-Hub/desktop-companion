-- ci/operations/github/projects.luau
--!strict

local Capability = require("../../integration/github/projects")

return function(args: { string })
    assert(args[2] == nil, "unexpected github projects arguments")
    local operation = args[1]
    assert(operation == "validate" or operation == "plan" or operation == "apply" or operation == "event",
        "expected github projects validate, plan, or apply")
    Capability.Run(operation)
end
