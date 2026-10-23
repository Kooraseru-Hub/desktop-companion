-- ci/operations/targets-build.luau
--!strict

local Implementation = require("../../fabricator/workflow")

return function(args: { string })
    assert(#args == 0, "unexpected targets-build arguments")
    Implementation.Run()
end
