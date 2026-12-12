-- source/hosts/linux.luau
--!strict

const Process = require("@lute/process")
local Host = {}

--- Build the Plasma distribution with the declared Linux host.
function Host.Build(): ()
	local result = Process.run({ "bash", "source/packaging/linux-ci.sh", "build" }, { stdio = "inherit" })
	assert(result.ok, `Linux build failed with status {result.exitcode}`)
end

return Host
