-- ci/operations/configure-editor.luau
--!strict

local Implementation = require("../../integration/configure-editor")

return function(args: { string })
    assert(#args == 0, "unexpected configure-editor arguments")
    Implementation.Run()
end
