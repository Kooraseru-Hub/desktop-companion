-- ci/operations/local-actions.luau
--!strict

local Implementation = require("../../integration/local-actions")

return function(args: { string })
    Implementation.Run(args)
end
