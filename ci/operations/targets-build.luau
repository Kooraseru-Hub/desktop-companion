-- ci/operations/targets-build.luau
--!strict

local Implementation = require("../fabricator/execute")

return function(args: { string })
	if #args ~= 0 then
		error("unexpected targets-build arguments", 0)
	end
	Implementation.Run()
end
