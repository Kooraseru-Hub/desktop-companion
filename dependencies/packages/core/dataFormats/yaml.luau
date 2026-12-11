-- dependencies/packages/core/dataFormats/yaml.luau
--!strict
const Process = require("@lute/process")
const Json = require("./json")
--- Decode YAML using the shared parser and propagate malformed-input failures.
local function decode(input: string)
	local result = Process.run({ "node", "dependencies/packages/core/dataFormats/parse.mjs", "yaml", input })
	if not result.ok then error(`Unable to decode yaml: {result.stderr}`, 0) end
	return Json.decode(result.stdout)
end
return { decode = decode, encode = Json.encode }
