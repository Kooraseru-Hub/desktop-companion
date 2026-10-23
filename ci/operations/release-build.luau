-- ci/operations/release-build.luau
--!strict

local Implementation = require("../../publication/releases/build")

return function(args: { string })
    assert(#args == 0, "unexpected release-build arguments")
    Implementation.Run()
end
