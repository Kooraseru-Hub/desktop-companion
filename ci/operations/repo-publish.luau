-- ci/operations/repo-publish.luau
--!strict

local Process = require("@lune/process")
local Stdio = require("@lune/stdio")
local Publication = require("../security/access/require-publication")

return function(args: { string })
    assert(#args == 0, "unexpected repo-publish arguments")
    Publication.Run()
    local result = Process.exec("bash", { "ci/publication/repo/publish-internal.sh" })
    assert(result.ok, result.stderr)
    Stdio.write(result.stdout)
end
