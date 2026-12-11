-- .github/components/governance/branches/build/readmeTemplate.luau
--!strict

const Json = require("@formats/json")
const Process = require("@lute/process")

const ReadmeTemplate = {}

export type Context = {
	repository: string,
	images: { [string]: string },
}

--- Resolve the repository and organization badge inventory once per branch build.
function ReadmeTemplate.Resolve(): Context
	local result = Process.run({ "node", ".github/components/governance/branches/build/readmeInventory.cjs" }, { timeout = 90 })
	assert(result.ok, "README badge resolution failed: " .. result.stderr)
	local data = Json.record(Json.decode(result.stdout))
	local repository = data.repository
	assert(type(repository) == "string", "Invalid repository identity")
	local images: { [string]: string } = {}
	for name, url in Json.record(data.images) do
		assert(type(url) == "string", "Invalid README image URL")
		images[name] = url
	end
	return { repository = repository, images = images }
end

--- Substitute named HTTPS image attributes and reject undeclared references.
function ReadmeTemplate.Images(source: string, images: { [string]: string }): string
	return (source:gsub('src="{{readme%.image%.([%w%-]+)}}"', function(name: string): string
		local url = assert(images[name], "Missing README image: " .. name)
		assert(url:match("^https://") and not url:find('[<>"%c]'), "Invalid GitHub image")
		local escaped = url:gsub("&", "&amp;")
		return 'src="' .. escaped .. '"'
	end))
end

return table.freeze(ReadmeTemplate)
