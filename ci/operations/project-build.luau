-- ci/operations/project-build.luau
--!strict

local Implementation = require("../../../source/build")

return function(args: { string })
    Implementation.Run(args)
end
