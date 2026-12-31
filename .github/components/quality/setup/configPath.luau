-- .github/components/quality/setup/configPath.luau
--!strict

const Process = require("@lute/process")
const RESOLVER = ".github/components/quality/setup/config-path.cjs"

local ConfigPath = {}

--- Resolve and validate a repository-owned GitHub configuration entry.
function ConfigPath.Resolve(name: string, kind: "file" | "directory", optional: boolean?): string?
	local arguments = { "node", RESOLVER, name, kind }
	if optional then table.insert(arguments, "--optional") end
	local result = Process.run(arguments)
	if not result.ok then error(result.stderr, 0) end
	local resolved = result.stdout:match("^([^\r\n]+)")
	return resolved
end

--- Require a repository file under the chosen configuration root.
function ConfigPath.Required(name: string): string
	local resolved = ConfigPath.Resolve(name, "file")
	assert(resolved, "Missing configuration file")
	return resolved
end

--- Validate an explicitly supplied repository file without changing input precedence.
function ConfigPath.Explicit(name: string): string
	local result = Process.run({ "node", RESOLVER, "--explicit", name })
	if not result.ok then error(result.stderr, 0) end
	local resolved = result.stdout:match("^([^\r\n]+)")
	assert(resolved, "Missing explicit configuration file")
	return resolved
end

return ConfigPath
