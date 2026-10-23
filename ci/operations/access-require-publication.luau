-- ci/operations/access-require-publication.luau
--!strict

local Implementation = require("../../security/access/require-publication")

return function(args: { string })
    assert(#args == 0, "unexpected access-require-publication arguments")
    Implementation.Run()
end
