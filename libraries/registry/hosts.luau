-- libraries/registry/hosts.luau
--!strict

local Hosts = {}

--# Modules

local Inputs = require("../bootstrap/inputs")
local Serde = require("@lune/serde")
local Shape = require("@registry/shape")
local PreflightChecks = require("../testing/preflight-checks")

--# Types

export type Declaration = { os: string, entry: string }
export type Target = {
	name: string,
	host: string,
	architecture: string,
	configuration: Shape.Object,
}
export type Module = {
	Architecture: (() -> string)?,
	Run: (Target, boolean?) -> (),
	Checks: (Target) -> { PreflightChecks.Check },
	Toolchain: ((Target) -> { [string]: string })?,
}

--# Helpers

local function identity(value: string): string
	assert(value:match("^[a-z][a-z0-9_]*$"), "invalid host or architecture folder: " .. value)
	return value
end

--# Functions

-- Folder paths register implementations. Policy files contain no identity or inventory.
-- A supplied reader/inventory keeps planning bound to the selected revision without executing it.
function Hosts.Discover(files: { string }, read: (string) -> string): ({ [string]: Declaration }, { Shape.Object })
	local inventory: { [string]: boolean } = {}
	local hosts: { [string]: Declaration } = {}
	local matrix: { Shape.Object } = {}
	for _, path in files do
		inventory[Shape.Relative(path)] = true
	end
	local sorted = table.clone(files)
	table.sort(sorted)
	for _, path in sorted do
		local os = path:match("^hosts/([^/]+)/build%.luau$")
		if not os then
			continue
		end
		identity(os)
		assert(inventory["hosts/" .. os .. "/runtime/mod.rs"], "missing runtime entry for host: " .. os)
		hosts[os] = { os = os, entry = "hosts/" .. os .. "/build" }
	end
	for _, path in sorted do
		local os, architecture = path:match("^hosts/([^/]+)/targets/([^/]+)/build%.toml$")
		if not os or not architecture then
			continue
		end
		identity(os)
		identity(architecture)
		assert(hosts[os], "target has no complete host entry: " .. path)
		local policy = Serde.decode("toml", read(path))
		assert(type(policy) == "table", "expected target build policy: " .. path)
		local entry = policy :: Shape.Object
		assert(
			entry.name == nil and entry.host == nil and entry.architecture == nil,
			"target identity comes from its folder: " .. path
		)
		entry.name = os .. "-" .. architecture
		entry.host = os
		entry.architecture = architecture
		table.insert(matrix, entry)
	end
	for os in hosts do
		local found = false
		for _, target in matrix do
			if target.host == os then
				found = true
			end
		end
		assert(found, "host has no target implementations: " .. os)
	end
	return hosts, matrix
end

function Hosts.Read(): ({ [string]: Declaration }, { Shape.Object })
	return Hosts.Discover(Inputs.Files("hosts"), Inputs.Read)
end

function Hosts.Resolve(
	hosts: { [string]: Declaration },
	matrix: unknown,
	target: string,
	os: string,
	architecture: string
): (Declaration, Target)
	local selected: Declaration? = nil
	local specification: Target? = nil
	for _, raw in Shape.Sequence(matrix) do
		assert(type(raw) == "table", "expected discovered target")
		local entry = raw :: Shape.Object
		local hostId = Shape.Text(entry.host, "target host")
		local host = assert(hosts[hostId], "unknown target host: " .. hostId)
		local name = Shape.Text(entry.name, "target name")
		local arch = Shape.Text(entry.architecture, "target architecture")
		if (target == "native" and host.os == os and arch == architecture) or target == name then
			assert(selected == nil, "ambiguous host target: " .. target)
			selected = host
			specification = { name = name, host = hostId, architecture = arch, configuration = entry }
		end
	end
	return assert(selected, "no discovered host target for " .. target .. " (" .. os .. "/" .. architecture .. ")"),
		assert(specification)
end

-- Load only the selected trusted checkout entry, then validate the callable host contract.
function Hosts.Load(entry: string): Module
	local load: (string) -> unknown = require
	local value =
		Shape.Object(load("../../" .. Shape.Relative(entry)), { "Run", "Checks", "Toolchain", "Architecture" })
	assert(type(value.Run) == "function" and type(value.Checks) == "function", "host requires Run and Checks")
	assert(value.Toolchain == nil or type(value.Toolchain) == "function", "invalid host Toolchain")
	assert(value.Architecture == nil or type(value.Architecture) == "function", "invalid host Architecture")
	return value :: Module
end

return Hosts
