-- ci/operations/images-build.luau
--!strict

local Implementation = require("../../fabricator/distribution/images/build")

return function(args: { string })
    Implementation.Run(args)
end
