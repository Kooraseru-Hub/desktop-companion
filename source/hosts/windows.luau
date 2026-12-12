-- source/hosts/windows.luau
--!strict

const Process = require("@lute/process")
local Host = {}

--- Run the existing native build and factory resource staging.
function Host.Build(): ()
	local result = Process.run({ "lune", "run", "source/packaging/windows-ci" }, { stdio = "inherit" })
	assert(result.ok, `Native Windows build failed with status {result.exitcode}`)
end

return Host
