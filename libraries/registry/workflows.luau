-- libraries/registry/workflows.luau
--!strict

local Workflows = {}

--# Modules

local Inputs = require("../bootstrap/inputs")
local Serde = require("@lune/serde")
local Shape = require("@registry/shape")
local Base64 = require("../bootstrap/base64")

--# Types

export type Document = { path: string, value: Shape.Object, source: string }
export type Catalogue = {
	documents: { Document },
	pipeline: Document,
	manual: Document,
	source: Document,
	pr: Document,
	verification: Document,
}

--# Helpers

local function object(value: unknown): Shape.Object
	return if type(value) == "table" then value :: Shape.Object else {}
end

local function inputs(document: Document, event: string): Shape.Object
	return object(object(object(document.value["on"])[event]).inputs)
end

local function runs(document: Document, fragment: string): boolean
	for _, raw in object(document.value.jobs) do
		for _, step in object(object(raw).steps) do
			local command = object(step).run
			if type(command) == "string" and command:find(fragment, 1, true) then
				return true
			end
		end
	end
	return false
end

--# Functions

-- Discover data at the selected revision. Do not execute workflow contents or
-- identify roles by display names/basenames. Ambiguous capabilities fail closed.
function Workflows.Discover(files: { string }, read: (string) -> string): Catalogue
	local documents: { Document } = {}
	local roles: { [string]: Document } = {}
	local function assign(role: string, document: Document)
		assert(not roles[role], `ambiguous workflow role {role}: {document.path}`)
		roles[role] = document
	end
	local paths = table.clone(files)
	table.sort(paths)
	for _, path in paths do
		if not path:match("^%.github/workflows/[^/]+%.ya?ml$") then
			continue
		end
		Shape.Relative(path)
		local source = read(path)
		local value = Serde.decode("yaml", source)
		assert(type(value) == "table", `expected workflow object: {path}`)
		local fields = value :: Shape.Object
		assert(type(fields.jobs) == "table" and next(fields.jobs) ~= nil, `expected workflow jobs: {path}`)
		local document: Document = { path = path, value = fields, source = source }
		table.insert(documents, document)
		local events = object(fields["on"])
		if events.pull_request_target ~= nil then
			assign("pr", document)
		end
		local call = inputs(document, "workflow_call")
		if call.operation ~= nil and call.pull_request ~= nil then
			assign("pipeline", document)
		end
		local manual = inputs(document, "workflow_dispatch")
		if manual.operation ~= nil and manual.pull_request ~= nil then
			assign("manual", document)
		end
		if events.pull_request ~= nil and runs(document, "preflight list") then
			assign("verification", document)
		end
	end
	local pipeline = assert(roles.pipeline, "missing reusable pipeline workflow shape")
	for _, document in documents do
		if object(document.value["on"]).push == nil then
			continue
		end
		for _, job in object(document.value.jobs) do
			if object(job).uses == `./{pipeline.path}` then
				assign("source", document)
				break
			end
		end
	end
	return {
		documents = documents,
		pipeline = pipeline,
		manual = assert(roles.manual, "missing manual build workflow shape"),
		source = assert(roles.source, "missing source pipeline entrypoint shape"),
		pr = assert(roles.pr, "missing PR acceptance workflow shape"),
		verification = assert(roles.verification, "missing independent verification workflow shape"),
	}
end

function Workflows.Read(): Catalogue
	return Workflows.Discover(Inputs.Files(".github/workflows"), Inputs.Read)
end

function Workflows.Role(catalogue: Catalogue, role: string): Document
	local selected = object(catalogue)[role]
	assert(
		type(selected) == "table"
			and type(object(selected).path) == "string"
			and type(object(selected).value) == "table",
		`unknown workflow role: {role}`
	)
	return selected :: Document
end

-- The caller supplies a repository-scoped, read-only API and a trusted ref.
function Workflows.Remote(request: (string) -> unknown, ref: string): Catalogue
	assert(ref:match("^[%w%._/%-]+$"), "invalid workflow revision")
	local inventory = request(`/contents/.github/workflows?ref={ref}`)
	assert(type(inventory) == "table", "expected remote workflow directory")
	local files: { string } = {}
	for _, entry in inventory do
		local item = object(entry)
		if item.type ~= "file" then
			continue
		end
		local path = Shape.Relative(item.path)
		assert(path:match("^%.github/workflows/[^/]+$"), "remote workflow escaped its directory")
		if path:match("%.ya?ml$") then
			table.insert(files, path)
		end
	end
	return Workflows.Discover(files, function(path)
		local response = object(request(`/contents/{path}?ref={ref}`))
		return Base64.Decode(Shape.Text(response.content, "workflow contents"))
	end)
end

function Workflows.DispatchPath(document: Document): string
	local controls = inputs(document, "workflow_dispatch")
	assert(controls.operation ~= nil and controls.pull_request ~= nil, "expected manual build dispatch contract")
	local filename = assert(document.path:match("^%.github/workflows/([^/]+%.ya?ml)$"), "invalid workflow path")
	return `/actions/workflows/{filename}/dispatches`
end

-- Authenticate the workflow document from the already verified controller SHA.
-- Hosted records supply the path; inspect that data instead of trusting a name.
function Workflows.HostedEntry(path: string, event: string, read: (string) -> string): boolean
	if not path:match("^%.github/workflows/[^/]+%.ya?ml$") then
		return false
	end
	Shape.Relative(path)
	local source = read(path)
	local fields = Serde.decode("yaml", source)
	if type(fields) ~= "table" then
		return false
	end
	local document: Document = { path = path, value = fields :: Shape.Object, source = source }
	if event == "workflow_dispatch" then
		local controls = inputs(document, event)
		return controls.operation ~= nil and controls.pull_request ~= nil
	end
	local documentFields = object(document.value)
	if event ~= "push" or object(documentFields["on"]).push == nil then
		return false
	end
	for _, raw in object(documentFields.jobs) do
		local reference = object(raw).uses
		if type(reference) ~= "string" or not reference:match("^%./%.github/workflows/[^/]+%.ya?ml$") then
			continue
		end
		local target = Shape.Relative(reference:sub(3))
		local value = Serde.decode("yaml", read(target))
		if type(value) ~= "table" then
			continue
		end
		local called: Document = { path = target, value = value :: Shape.Object, source = "" }
		local controls = inputs(called, "workflow_call")
		if controls.operation ~= nil and controls.pull_request ~= nil then
			return true
		end
	end
	return false
end

return Workflows
