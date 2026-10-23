-- ci/operations/receipts.luau
--!strict

local Implementation = require("../../security/receipts/cli")

return function(args: { string })
    Implementation.Run(args)
end
