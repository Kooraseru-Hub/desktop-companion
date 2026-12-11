-- .github/components/distribution/packages/build/packageBuilder.luau
--!strict

const Fs = require("@std/fs")
const Json = require("@formats/json")
const PackageRecords = require("./packageRecords")

local PackageBuilder = {}
PackageBuilder.__index = PackageBuilder
export type PackageBuilder = setmetatable<{}, typeof(PackageBuilder)>

const OUTPUT_ROOT = "build/github/packages"

--- Create a regular output directory without following symbolic links.
local function ensureDirectory(path: string): ()
	local metadata = (if Fs.exists(path) then Fs.type(path) else nil)
	if metadata == "link" then
		error(`Refusing to write through a symlink: {path}`, 0)
	end
	if metadata == nil then
		Fs.createDirectory(path, { makeParents = true })
	elseif metadata ~= "dir" then
		error(`Expected a directory: {path}`, 0)
	end
end

--- Validate package records and stage their declared files under the build output.
function PackageBuilder.Run(_: PackageBuilder): string?
	local records = PackageRecords.Read()
	local metadata = (if Fs.exists(OUTPUT_ROOT) then Fs.type(OUTPUT_ROOT) else nil)

	-- Only replace a normal output directory; never follow a symbolic link.
	if metadata == "link" then
		error(`Refusing to replace a symlink: {OUTPUT_ROOT}`, 0)
	elseif metadata == "dir" then
		Fs.removeDirectory(OUTPUT_ROOT, { recursive = true })
	elseif metadata ~= nil then
		error(`Expected directory: {OUTPUT_ROOT}`, 0)
	end

	-- Recreate the staging hierarchy after validating the old output.
	ensureDirectory("build")
	ensureDirectory("build/github")
	ensureDirectory(OUTPUT_ROOT)
	local index: { PackageRecords.Entry } = {}

	-- Stage each package independently and record its emitted files.
	for _, entry in records.entries do
		local directory = `{OUTPUT_ROOT}/{entry.name}`
		ensureDirectory(directory)
		local files: { string } = {}

		for _, source in entry.files do
			local filename = source:match("([^/]+)$")
			if not filename then
				error(`Invalid package file: {source}`, 0)
			end
			Fs.copy(source, `{directory}/{filename}`)
			table.insert(files, `{entry.name}/{filename}`)
		end

		Fs.copy(entry.description, `{directory}/README.md`)
		table.insert(index, {
			name = entry.name,
			files = files,
			description = `{entry.name}/README.md`,
			format = entry.format,
			repository = entry.repository,
			version = entry.version,
		})
	end

	-- Write the completed index only after all packages have been staged.
	Fs.writeStringToFile(
		`{OUTPUT_ROOT}/index.json`,
		(Json.encode({ onExisting = records.onExisting, packages = index }):gsub('"packages":{}', '"packages":[]'))
	)
	if #index == 0 then
		print("No package records configured; staged an empty inventory (no package publication)")
		return "skipped"
	end
	print(`Staged {#index} package records into {OUTPUT_ROOT}`)
	return nil
end

--- Construct an independent package staging operation.
function PackageBuilder.new(): PackageBuilder
	return setmetatable({}, PackageBuilder)
end


return PackageBuilder
