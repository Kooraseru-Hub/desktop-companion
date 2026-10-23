-- ci/operations/validate.luau
--!strict

local Stdio = require("@lune/stdio")
local Validation = require("../validation")

return function(args: { string })
    assert(#args == 0, "unexpected validate arguments")
    Validation.Run(function(name: string, opening: boolean)
        Stdio.write(if opening then "::group::Validate / " .. name .. "\n" else "::endgroup::\n")
    end)
end
