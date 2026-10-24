-- ci/main.luau
--!strict

-- The executable boundary is discovered from ci/operations/.
-- Operations implement their own argument and permission contracts.
local Process = require("@lune/process")
local Operations = require("../libraries/operations")

Operations.Run(Process.args)
