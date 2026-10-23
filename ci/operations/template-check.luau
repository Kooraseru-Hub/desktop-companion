-- ci/operations/template-check.luau
--!strict

local Implementation = require("../../validation/template")

return function(args: { string })
    Implementation.Run(args)
end
