-- ci/operations/release-cli.luau
--!strict

local Implementation = require("../../publication/releases/cli")

return function(args: { string })
    Implementation.Run(args)
end
