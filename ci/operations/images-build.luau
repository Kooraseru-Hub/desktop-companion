-- ci/operations/images-build.luau
--!strict

local Implementation = require("../fabricator/images")

return function(args: { string })
    Implementation.Run(args)
end
