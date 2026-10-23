-- ci/operations/distribution-package.luau
--!strict

local Implementation = require("../../fabricator/distribution/package")

return function(args: { string })
    assert(#args == 0, "unexpected distribution-package arguments")
    Implementation.Run()
end
