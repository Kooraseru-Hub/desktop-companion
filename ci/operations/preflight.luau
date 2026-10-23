-- ci/operations/preflight.luau
--!strict

local Implementation = require("../../validation/preflight")

return function(args: { string })
    Implementation.Run(args)
end
