-- ci/operations/native-compat.luau
--!strict

local Process = require("@lune/process")
local Stdio = require("@lune/stdio")

return function(args: { string })
    assert(#args == 0, "unexpected native-compat arguments")
    local result = Process.exec("node", { "--test", "ci/libraries/bootstrap/native.test.mjs" })
    Stdio.write(result.stdout)
    assert(result.ok, result.stderr)
end
