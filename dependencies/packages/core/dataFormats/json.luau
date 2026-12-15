-- dependencies/packages/core/dataFormats/json.luau
--!strict

const Json = require("@std/json")

export type Value = Json.Value
export type Object = Json.Object
export type Array = Json.Array

-- The standard JSON library marks objects internally. Keep that detail inside
-- this module so configuration consumers see ordinary named fields.
--- Normalize plain Luau values into the standard JSON library's typed representation.
local function value(input: Json.Value): Json.Value
	if input == nil then
		return nil
	elseif type(input) == "boolean" then
		return input
	elseif type(input) == "string" then
		return input
	elseif type(input) == "number" then
		return input
	end

	-- Reject unsupported values from untyped callers before inspecting table keys.
	if type(input) ~= "table" then
		error(`Unsupported JSON type: {type(input)}`, 0)
	end
	local items = input

	-- A nonempty sequence must have contiguous numeric keys.
	if #items > 0 then
		local result: Json.Array = {}
		for key, item in items do
			if type(key) ~= "number" or key % 1 ~= 0 or key < 1 or key > #items then
				error("Invalid JSON array key", 0)
			end
			result[key] = value(item)
		end
		return result
	end

	-- Encode remaining tables as string-keyed JSON objects.
	local result: Json.Object = Json.object({})

	-- Object keys must be strings; reject mixed tables instead of dropping entries.
	for key, item in items do
		if type(key) ~= "string" then
			error("JSON object keys must be strings", 0)
		end
		result[key] = value(item)
	end
	return result
end

--- Serialize a plain Luau value, rejecting unsupported types and keys.
local function encode(input: Json.Value): string
	return Json.serialize(value(input))
end

--- Convert a decoded JSON value into plain Luau tables recursively.
local function plain(input: Json.Value): Json.Value
	if type(input) ~= "table" then
		return input
	end
	local object = Json.asObject(input)

	-- Preserve decoded object fields while dropping internal object metadata.
	if object then
		local result: Json.Object = {}
		for key, item in object do
			if type(key) == "string" then
				result[key] = plain(item)
			end
		end
		return result
	end

	-- Copy array elements recursively without retaining decoder metadata.
	local result: Json.Array = {}
	local array = assert(Json.asArray(input), "Expected a JSON array")
	for _, item in array do
		table.insert(result, plain(item))
	end
	return result
end

--- Deserialize JSON and return ordinary Luau values.
local function decode(input: string): Json.Value
	return plain(Json.deserialize(input))
end

--- Validate an object and copy its string-keyed entries into a plain record.
local function record(input: Value): Object
	if type(input) ~= "table" then
		error("Expected a data object", 0)
	end
	local result: Object = {}
	for key, item in input do
		if type(key) ~= "string" then
			error("Expected string object keys", 0)
		end
		result[key] = item
	end
	return result
end

--- Distinguish the JSON null sentinel from other decoded values.
local function isNull(input: Value): boolean
	return input == Json.null
end

return { encode = encode, decode = decode, record = record, isNull = isNull }
