-- ci/operations/release-publish.luau
--!strict

local Publication = require("../security/access/require-publication")
local Release = require("../publication/releases/publish")

return function(args: { string })
    assert(#args == 0, "unexpected release-publish arguments")
    Publication.Run()
    Release.Run()
end
