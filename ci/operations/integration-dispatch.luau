-- ci/operations/integration-dispatch.luau
--!strict

local Implementation = require("../../integration/dispatch")

return function(args: { string })
    assert(#args == 0, "unexpected integration-dispatch arguments")
    Implementation.Run()
end
