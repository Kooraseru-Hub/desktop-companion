-- ci/operations/pages-build.luau
--!strict

local Implementation = require("../../publication/pages/build")

return function(args: { string })
    assert(#args == 0, "unexpected pages-build arguments")
    Implementation.Run()
end
