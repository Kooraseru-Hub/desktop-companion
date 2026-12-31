-- dependencies/packages/core/hostRunner/build.luau
--!strict

const Fs = require("@std/fs")
const Glob = require("@formats/glob")
const Toml = require("@formats/toml")
const Json = require("@formats/json")
const Process = require("@lute/process")

local HostBuilder = {}
HostBuilder.__index = HostBuilder

export type HostBuilder = setmetatable<{}, typeof(HostBuilder)>

const TARGETS = "source/packaging/targets.cjs"
const LAYOUT = "dependencies/packages/core/hostRunner/layout.cjs"

--- Build validated host targets selected from the canonical target matrix.
local function buildCanonical(target: string?): ()
	local args = { "node", TARGETS, "matrix" }
	const result = Process.run(args)
	if not result.ok then error(result.stderr, 0) end
	const rows = Json.decode(result.stdout)
	if type(rows) ~= "table" then error("Invalid product target matrix", 0) end
	local built = 0
	for _, value in rows do
		const row = Json.record(value)
		if type(row.id) ~= "string" or type(row.target) ~= "string" then
			error("Invalid product target identity", 0)
		end

		if target and target ~= row.target and target ~= row.id then continue end
		const run = Process.run({ "node", TARGETS, "run", "--target", row.target, "build" }, { stdio = "inherit" })
		if not run.ok then Process.exit(run.exitcode) end
		built += 1
	end

	if target and built ~= 1 then error(`Unknown CI_HOST_TARGET {target}`, 0) end
end

--- Validate the host contracts, build the selected host or all hosts, and check declared artifacts.
function HostBuilder.Run(_: HostBuilder): ()
	const layout = Process.run({ "node", LAYOUT })
	if not layout.ok then error(layout.stderr, 0) end
	if layout.stdout:match("^canonical") then
		buildCanonical(Process.env.CI_HOST_TARGET)
		return
	end

	if not (Fs.exists("build") and Fs.type("build") == "dir") then
		Fs.createDirectory("build", { makeParents = true })
	end

	local entries = Glob.Find("source/hosts/*/host.toml")
	if #entries == 0 then
		error("No host contracts discovered under source/hosts", 0)
	end

	-- Native GitHub matrix jobs independently build the selected declared host.
	-- Without CI_HOST_TARGET the normal local Build still builds every host.
	local target = Process.env.CI_HOST_TARGET
	if target and (target == "" or not target:match("^[a-z][a-z0-9-]*$")) then
		error("CI_HOST_TARGET must be a safe declared host identity", 0)
	end
	local selected = 0

	-- Resolve each host contract before selecting the requested build target.
	for _, contractPath in entries do
		local hostName = contractPath:match("^source/hosts/([a-z0-9-]+)/host%.toml$")
		if not hostName then error("Unexpected host contract path", 0) end
		if target and hostName ~= target then continue end
		selected += 1
		local directory = contractPath:gsub("/host%.toml$", "")
		local entry = `{directory}/init.luau`
		if not (Fs.exists(entry) and Fs.type(entry) == "file") then
			error(`{directory}: a host requires a regular init.luau implementation`, 0)
		end
		const decoded = Json.record(Toml.decode(Fs.readFileToString(contractPath)))
		if type(decoded) ~= "table" or type(decoded.artifacts) ~= "table" or #decoded.artifacts == 0 then
			error(`{contractPath}: artifacts must be a nonempty array`, 0)
		end

		if decoded.architecture ~= "aarch64" and decoded.architecture ~= "x86_64" then
			error(`{contractPath}: architecture must select aarch64 or x86_64`, 0)
		end
		for field in decoded do
			if field ~= "artifacts" and field ~= "architecture" then
				error(`{contractPath}: unsupported host field {tostring(field)}`, 0)
			end
		end

		local modulePath = `@workspace/{directory}`
		local loaded, host = xpcall(require, tostring, modulePath)
		if not loaded then
			error(`{entry}: unable to load host module: {host}`, 0)
		end
		if type(host) ~= "table" or type(host.Build) ~= "function" then
			error(`{entry}: host module must return a table with Build()`, 0)
		end
		local outputs: { string } = {}
		for _, output in decoded.artifacts do
			if type(output) ~= "string" then error(`{contractPath}: artifacts must be strings`, 0) end
			table.insert(outputs, output)
		end
		local declaredOutputs: { [string]: boolean } = {}

		for _, output in outputs do
			if type(output) ~= "string" or not output:match("^build/artifacts/[^/].*") then
				error(`{contractPath}: every artifact must be a path under build/artifacts`, 0)
			end

			for segment in output:gmatch("[^/]+") do
				if segment == "." or segment == ".." then
					error(`{contractPath}: unsafe artifact path {output}`, 0)
				end
			end

			if declaredOutputs[output] then
				error(`{contractPath}: duplicate artifact path {output}`, 0)
			end
			declaredOutputs[output] = true
		end

		local buildHost: () -> () = host.Build
		buildHost()

		for _, output in outputs do
			if not (Fs.exists(output) and Fs.type(output) == "file") then
				error(`{directory}: declared artifact was not produced: {output}`, 0)
			end
		end

		print(`Built host from {entry}`)
	end

	-- An explicitly selected target must match exactly one contract.
	if target and selected ~= 1 then error(`Unknown CI_HOST_TARGET {target}`, 0) end
end

--- Construct an independent host build operation.
function HostBuilder.new(): HostBuilder
	local fields = {}
	return setmetatable(fields, HostBuilder)
end


return HostBuilder
