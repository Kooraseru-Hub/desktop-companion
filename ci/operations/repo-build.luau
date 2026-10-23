-- ci/operations/repo-build.luau
--!strict

local Implementation = require("../../publication/repo/build")

return function(args: { string })
    assert(#args == 0, "unexpected repo-build arguments")
    Implementation.Run()
end
