-- dependencies/packages/checks/ruleLinter/editor.luau
--!strict

const Parser = require("@std/syntax/parser")
const Fs = require("@std/fs")
const Io = require("@std/io")
const Hash = require("@formats/hash")
const Json = require("@formats/json")
const Runner = require("@ruleLinter/runner")
const Diagnostic = require("@ruleLinter/diagnostic")
const Rule = require("@ruleLinter/rule")

type Variant = { index: number, settings: Json.Value }
type Entry = {
	id: string, directory: string, entry: string, readme: string,
	configurable: boolean, settings: Json.Value, variants: { Variant },
	settingsFor: { [string]: number },
}
type Request = { sources: { string }, entries: { Entry }, scoped: { source: string?, fixture: boolean? }? }

--- Require a string from the decoded editor protocol rather than asserting its type.
local function text(value: Json.Value, field: string): string
	if type(value) ~= "string" then error("Invalid editor request string: " .. field, 0) end
	return value
end

--- Require a numeric field from the decoded editor protocol.
local function numberField(value: Json.Value, field: string): number
	if type(value) ~= "number" then error("Invalid editor request number: " .. field, 0) end
	return value
end

--- Require a boolean field from the decoded editor protocol.
local function booleanField(value: Json.Value, field: string): boolean
	if type(value) ~= "boolean" then error("Invalid editor request boolean: " .. field, 0) end
	return value
end

--- Preserve array ordering and reject nonnumeric or sparse keys.
local function array(value: Json.Value, field: string): Json.Array
	if type(value) ~= "table" then error("Invalid editor request array: " .. field, 0) end
	const items: Json.Array = {}
	for index, item in value do
		if type(index) ~= "number" or index % 1 ~= 0 or index < 1 or index > #value then
			error("Invalid editor request array index: " .. field, 0)
		end
		items[index] = item
	end
	return items
end

--- Decode a rule entry while validating every field used by the editor runner.
local function readEntry(value: Json.Value): Entry
	const fields = Json.record(value)
	const variants: { Variant } = {}
	const settingsFor: { [string]: number } = {}

	-- Configuration variants are selected by their numeric index.
	for _, item in array(fields.variants, "variants") do
		const variant = Json.record(item)
		table.insert(variants, { index = numberField(variant.index, "variant.index"), settings = variant.settings })
	end
	-- Validate the source-to-settings index before evaluating a rule.
	for path, index in Json.record(fields.settingsFor) do
		settingsFor[path] = numberField(index, "settingsFor")
	end
	return {
		id = text(fields.id, "id"), directory = text(fields.directory, "directory"),
		entry = text(fields.entry, "entry"), readme = text(fields.readme, "readme"),
		configurable = booleanField(fields.configurable, "configurable"),
		settings = fields.settings, variants = variants, settingsFor = settingsFor,
	}
end

--- Validate the incoming editor request before loading any rule module.
local function readRequest(value: Json.Value): Request
	const fields = Json.record(value)
	const sources: { string } = {}
	const entries: { Entry } = {}
	-- Validate all source paths and rule entries before processing them.
	for _, source in array(fields.sources, "sources") do
		table.insert(sources, text(source, "source"))
	end
	-- Preserve the supplied rule order and checked configuration.
	for _, entry in array(fields.entries, "entries") do
		table.insert(entries, readEntry(entry))
	end
	local scoped: { source: string?, fixture: boolean? }? = nil

	-- A scoped request may carry an unsaved source buffer and a fixture flag.
	if fields.scoped ~= nil then
		const data = Json.record(fields.scoped)
		const source = data.source
		const fixture = data.fixture
		if source ~= nil and type(source) ~= "string" then error("Invalid scoped.source", 0) end
		if fixture ~= nil and type(fixture) ~= "boolean" then error("Invalid scoped.fixture", 0) end
		scoped = { source = if type(source) == "string" then source else nil, fixture = if type(fixture) == "boolean" then fixture else nil }
	end
	return { sources = sources, entries = entries, scoped = scoped }
end

const request = readRequest(Json.decode(Io.input()))
const sources: { Rule.Context } = {}
const sourceHashes: { [string]: string } = {}
for _, path in request.sources do
	local source = if request.scoped and request.scoped.source ~= nil then request.scoped.source else Fs.readFileToString(path)
	if request.scoped and not pcall(Parser.parseBlock, source) then
		print("::rule-incomplete::")
		return
	end
	sourceHashes[path] = Hash.sha256(source)
	table.insert(sources, { path = path, source = source })
end

if #request.entries == 0 then
	print("Repository rules: no validators discovered")
end

--- Emit a source-hashed finding with its fixture and checker provenance for the editor.
local function emit(file: string, rule: Entry, finding: Diagnostic.Finding, fixture: boolean, failure: ("fixture" | "checker")?)
	print("::rule-finding::" .. Json.encode({
		file = file, sourceHash = sourceHashes[file], source = if fixture then "Rule fixture" else rule.id,
		rule = rule.id, ruleDoc = rule.readme, fixture = fixture,
		fixtureFailure = if failure == "fixture" then true else nil,
		checkerFailure = if failure == "checker" then true else nil,
		line = finding.line, column = finding.column, endLine = finding.endLine, endColumn = finding.endColumn,
		severity = finding.severity, message = finding.message, related = finding.related, fix = finding.fix,
	}))
end

--- Report an unexpected rule failure as an error attributed to the checker.
local function checkerFailed<T>(rule: Entry, failure: T)
	emit(rule.entry, rule, {
		line = 1, column = 1, endLine = 1, endColumn = 1, severity = "error",
		message = "Checker failed: " .. tostring(failure),
	}, false, "checker")
end

--- Report a rule configuration error with the optional failing settings index.
local function settingsFailed<T>(rule: Entry, failure: T, index: number?)
	print("::rule-settings-error::" .. Json.encode({ rule = rule.id, message = tostring(failure), index = index }))
end

const prepared: { { rule: Entry, validators: { [number]: Rule.Rule } } } = {}
for _, rule in request.entries do
	local loaded, module = pcall(Runner.Load, rule.entry)
	if not loaded then
		checkerFailed(rule, module)
		continue
	end
	if rule.configurable and type(module.Create) ~= "function" then
		checkerFailed(rule, "A rule with settings.json must export Create(settings)")
		continue
	end
	local configured, validator = pcall(Runner.Configure, module, rule.settings)

	if not configured then
		if rule.configurable then
			settingsFailed(rule, validator)
			return
		end
		checkerFailed(rule, validator)
		continue
	end

	local validators = { [0] = validator }

	for _, variant in rule.variants do
		local valid, scoped = pcall(Runner.Configure, module, variant.settings)
		if not valid then
			settingsFailed(rule, scoped, variant.index)
			return
		end
		validators[variant.index] = scoped
	end

	table.insert(prepared, { rule = rule, validators = validators })
end

for _, item in prepared do
	local rule, validators = item.rule, item.validators
	local grouped: { [number]: { Rule.Context } } = {}

	for _, source in sources do
		local index = rule.settingsFor[source.path] or 0
		local group = grouped[index]
		if not group then
			group = {}
			grouped[index] = group
		end
		table.insert(group, source)
	end

	for index, group in grouped do
		local checked, diagnostics = pcall(Runner.Check, validators[index], rule.id, group)
		if checked then
			for _, diagnostic in diagnostics do
				emit(diagnostic.path, rule, diagnostic.finding, false)
			end
		else
			checkerFailed(rule, diagnostics)
		end
	end

	if request.scoped and not request.scoped.fixture then continue end

	for _, category in { "valid", "invalid", "review" } do
		local directory = rule.directory .. "/tests/" .. category
		if Fs.exists(directory) then
			local function collect(actualDirectory: string, virtualPrefix: string, fixtureSources: { Rule.Context }, fixtureFiles: { [string]: string })
				for _, file in Fs.listDirectory(actualDirectory) do
					local actualPath = actualDirectory .. "/" .. file.name
					local virtualPath = virtualPrefix .. "/" .. file.name
					if file.type == "dir" then
						collect(actualPath, virtualPath, fixtureSources, fixtureFiles)
					elseif file.name:match("%.luau$") then
						local source = Fs.readFileToString(actualPath)
						sourceHashes[actualPath] = Hash.sha256(source)
						fixtureFiles[virtualPath] = actualPath
						table.insert(fixtureSources, { path = virtualPath, source = source })
					end
				end
			end

			for _, testCase in Fs.listDirectory(directory) do
				local casePath = directory .. "/" .. testCase.name
				local caseVirtualPath = "source/" .. testCase.name
				local fixtureSources: { Rule.Context } = {}
				local fixtureFiles: { [string]: string } = {}

				if testCase.type == "dir" then
					collect(casePath, caseVirtualPath, fixtureSources, fixtureFiles)
				elseif testCase.name:match("%.luau$") then
					local source = Fs.readFileToString(casePath)
					sourceHashes[casePath] = Hash.sha256(source)
					local virtualPath = "source/" .. testCase.name
					fixtureFiles[virtualPath] = casePath
					table.insert(fixtureSources, { path = virtualPath, source = source })
				end

				if #fixtureSources == 0 then continue end
				local checked, findings = pcall(Runner.Check, validators[0], rule.id, fixtureSources)
				local failure: string?

				if not checked then
					failure = "Fixture checker failed: " .. tostring(findings)
				elseif (#findings > 0) ~= (category == "invalid") then
					failure = "Unexpected " .. category .. " fixture result"
				end

				local failurePath = if testCase.type == "dir" and Fs.exists(casePath .. "/init.luau")
					then casePath .. "/init.luau" else fixtureFiles[fixtureSources[1].path]
				if failure then
					emit(failurePath, rule, { line = 1, column = 1, endLine = 1, endColumn = 1, severity = "error", message = failure }, false, "fixture")
					continue
				end
				for _, diagnostic in findings do
					local actualPath = fixtureFiles[diagnostic.path]
					if actualPath then emit(actualPath, rule, diagnostic.finding, true) end
				end
			end
		end
	end
end
