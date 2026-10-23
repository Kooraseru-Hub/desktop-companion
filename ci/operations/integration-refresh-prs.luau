-- ci/operations/integration-refresh-prs.luau
--!strict

local Implementation = require("../../integration/refresh-prs")

return function(args: { string })
    Implementation.Run(args)
end
