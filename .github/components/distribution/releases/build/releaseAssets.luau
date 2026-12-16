-- .github/components/distribution/releases/build/releaseAssets.luau
--!strict

const Fs = require("@std/fs")
const Process = require("@lute/process")
const Hash = require("@formats/hash")
const Glob = require("@formats/glob")
const Json = require("@formats/json")

local ReleaseAssets = {}
export type Asset = { name: string, path: string, digest: string }

--- Stage committed ModuleScripts or build artifacts from the selected release commit.
function ReleaseAssets.Stage(patterns: Json.Value, directory: string, commit: string): { Asset }
	local assets: { Asset } = {}
	if patterns == nil then
		return assets
	end
	if type(patterns) ~= "table" then
		error("release.assets must be an array of source files or build-output globs", 0)
	end
	if #patterns == 0 then
		return assets
	end
	-- Track source paths and staged names independently to reject collisions.
	local sources: { [string]: boolean } = {}
	local names: { [string]: boolean } = {}
	local checkedBuildCommit = false

	--- Write or copy one asset and record the checksum of the staged bytes.
	local function stage(path: string, contents: string?)
		if sources[path] then
			return
		end
		sources[path] = true
		local name = path:match("([^/]+)$")
		if not name or not name:match("^[%w][%w_.%-]*$") or names[name:lower()] then
			error(`Duplicate or unsafe release asset filename: {path}`, 0)
		end
		names[name:lower()] = true
		Fs.createDirectory(directory, { makeParents = true })
		local destination = `{directory}/{name}`

		-- Stage Git blob contents directly and copy build artifacts from the verified checkout.
		if contents then
			Fs.writeStringToFile(destination, contents)
		else
			Fs.copy(path, destination)
		end

		-- Hash the staged bytes so the digest describes the file that will be published.
		table.insert(assets, { name = name, path = destination, digest = "sha256:" .. Hash.sha256(Fs.readFileToString(destination)) })
	end

	-- Validate each glob and reject source or output-name collisions.
	for index, pattern in patterns do
		if
			type(index) ~= "number"
			or type(pattern) ~= "string"
			or pattern:find("\\", 1, true)
			or pattern:find("[:%c]")
		then
			error("Invalid release asset path", 0)
		end

		for segment in pattern:gmatch("[^/]+") do
			if segment == "." or segment == ".." then
				error("Unsafe release asset glob", 0)
			end
		end

		if pattern:sub(1, 7) == "source/" then
			if not pattern:match("^source/[%w_./%-]+%.luau?$") or pattern:find("//", 1, true) then
				error(`Expected an exact ModuleScript path under source/: {pattern}`, 0)
			end
			-- Read the selected Git object so the published bytes can never come from another checkout.
			local entry = Process.run({ "git", "ls-tree", commit, "--", ":(literal)" .. pattern })
			local mode, blob = entry.stdout:match("^(%d+) blob (%x+)\t")
			if not entry.ok or not blob or (mode ~= "100644" and mode ~= "100755") then
				error(`ModuleScript is missing or is not a regular file at {commit}: {pattern}`, 0)
			end
			local content = Process.run({ "git", "cat-file", "blob", blob })
			if not content.ok then
				error(`Cannot read ModuleScript at {commit}: {pattern}`, 0)
			end
			stage(pattern, content.stdout)
			continue
		end

		if pattern:sub(1, 6) ~= "build/" then
			error("release.assets must select a ModuleScript under source/ or a glob under build/", 0)
		end

		if not checkedBuildCommit then
			local head = Process.run({ "git", "rev-parse", "HEAD" })
			if not head.ok or head.stdout:gsub("%s+$", "") ~= commit then
				error("Release build artifacts must come from the checked-out release commit", 0)
			end
			checkedBuildCommit = true
		end

		if Glob.Overlaps(pattern, "build/github/**") then
			error("Release assets must select build deliverables outside generated repository content", 0)
		end
		local count = 0

		for _, path in Glob.Find(pattern) do
			local metadata = (if Fs.exists(path) then Fs.type(path) else nil)
			if metadata == "dir" then
				continue
			end
			if metadata ~= "file" then
				error(`Release asset is not a regular file: {path}`, 0)
			end
			count += 1
			stage(path, nil)
		end

		if count == 0 then
			error(`Release asset glob matches no files: {pattern}`, 0)
		end
	end

	-- Sort the validated assets for deterministic publication.
	table.sort(assets, function(left: Asset, right: Asset): boolean
		return left.name < right.name
	end)
	return assets
end

return ReleaseAssets
