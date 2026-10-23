-- ci/operations/access-resolve.luau
--!strict

local Implementation = require("../../security/access/resolve")

return function(args: { string })
    assert(#args == 0, "unexpected access-resolve arguments")
    Implementation.Run()
end
