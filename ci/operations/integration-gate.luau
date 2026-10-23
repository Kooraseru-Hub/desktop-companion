-- ci/operations/integration-gate.luau
--!strict

local Implementation = require("../../integration/gate")

return function(args: { string })
    assert(#args == 0, "unexpected integration-gate arguments")
    Implementation.Run()
end
