--!strict

-- Lune-compatible shape projections and contract evaluation. No Roblox services,
-- filesystem inventory, workflow execution, or global registration occurs here.
-- Design reference: https://github.com/Kooraseru/Arbor
-- Type API: https://luau.org/types-library/
local Arbor = {}

export type Finding = { id: string, message: string, status: "failed" | "error" }
export type Rule<Input> = { id: string, message: string, Accept: (Input) -> boolean }
export type Case = { id: string, status: "passed" | "failed" | "error", message: string? }
export type Evaluation = { cases: { Case }, findings: { Finding } }

-- Project validator return types from a concrete analyzer-visible table.
-- Filesystem names remain runtime data unless an analyzer supplies their shape.
export type function Parsed(validators: type): type
	assert(validators:is("table"), "validators need a concrete table shape")
	local result = types.newtable()
	for key, property in validators:properties() do
		local validator = property.read
		assert(validator and validator:is("function"), "each field needs a validator")
		local head = validator:returns().head
		assert(head and #head == 1, "a field validator must return one value")
		result:setproperty(key, head[1])
	end
	return result
end

export type Validation<Value> = { value: Value?, findings: { Finding } }

-- Run every independent contract so one failure cannot hide later diagnostics.
-- A predicate crash is an execution error, never a failed assertion or a pass.
function Arbor.Evaluate<Input>(input: Input, rules: { Rule<Input> }): Evaluation
	local cases: { Case } = {}
	local findings: { Finding } = {}
	local seen: { [string]: boolean } = {}
	for _, rule in rules do
		local status: "passed" | "failed" | "error" = "passed"
		local message: string? = nil
		if rule.id == "" or seen[rule.id] then
			status, message = "error", `missing or duplicate contract ID: {rule.id}`
		else
			seen[rule.id] = true
			local ok, accepted = pcall(rule.Accept, input)
			if not ok then
				status, message = "error", tostring(accepted)
			elseif type(accepted) ~= "boolean" then
				status, message = "error", `contract {rule.id} must return boolean`
			elseif not accepted then
				status, message = "failed", rule.message
			end
		end
		table.insert(cases, { id = rule.id, status = status, message = message })
		if status ~= "passed" then
			table.insert(findings, { id = rule.id, status = status, message = message or rule.message })
		end
	end
	return { cases = cases, findings = findings }
end

-- Optional runtime enforcement consumes exactly the same contracts as preflight.
-- Consumers must not use a failed evaluation as authorization to continue.
function Arbor.Require<Input>(input: Input, rules: { Rule<Input> })
	local evaluation = Arbor.Evaluate(input, rules)
	if #evaluation.findings == 0 then
		return
	end
	local messages = {}
	for _, finding in evaluation.findings do
		table.insert(messages, `{finding.id}: {finding.message}`)
	end
	error(table.concat(messages, "\n"), 2)
end

-- Validate fields at the raw boundary and collect all reader failures. A typed
-- value is exposed only after every declared reader and unknown-key check passes.
-- Readers return one typed value or raise a descriptive validation error.
function Arbor.Parse<Validators>(input: unknown, validators: Validators): Validation<Parsed<Validators>>
	local findings: { Finding } = {}
	local function invalid(id: string, message: string)
		local finding: Finding = { id = id, message = message, status = "failed" }
		table.insert(findings, finding)
	end
	if type(input) ~= "table" or type(validators) ~= "table" then
		invalid("object", "expected object and validator table")
		return { findings = findings }
	end
	local raw = input :: { [unknown]: unknown }
	local declarations = validators :: { [string]: unknown }
	local result: { [string]: unknown } = {}
	for key in raw do
		if type(key) ~= "string" or declarations[key] == nil then
			invalid(tostring(key), "undeclared field")
		end
	end
	for key, validator in declarations do
		if type(validator) ~= "function" then
			invalid(key, "field reader must be callable")
			continue
		end
		local read = validator :: (unknown) -> unknown
		local ok, value = pcall(read, raw[key])
		if not ok then
			invalid(key, tostring(value))
			continue
		end
		result[key] = value
	end
	if #findings > 0 then
		return { findings = findings }
	end
	return { value = result :: Parsed<Validators>, findings = findings }
end

return Arbor
