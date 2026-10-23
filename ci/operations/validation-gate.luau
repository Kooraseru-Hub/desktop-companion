-- ci/operations/validation-gate.luau
--!strict

local Implementation = require("../../validation/gate")

return function(args: { string })
    assert(#args == 0, "unexpected validation-gate arguments")
    Implementation.Run()
end
