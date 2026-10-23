-- ci/operations/repo-verify.luau
--!strict

local Implementation = require("../../publication/repo/verify")

return function(args: { string })
    assert(#args == 0, "unexpected repo-verify arguments")
    Implementation.Run()
end
