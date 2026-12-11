-- .github/components/distribution/releases/build/conflictPolicy.luau
--!strict

local ConflictPolicy = {}

export type Policy = "skip" | "fail" | "replace"

--- Validate the configured conflict policy, defaulting to replacement.
function ConflictPolicy.Parse<T>(value: T, label: string): Policy
	if value == nil then
		return "replace"
	end

	if value == "skip" then
		return "skip"
	elseif value == "fail" then
		return "fail"
	elseif value == "replace" then
		return "replace"
	end

	error(`{label}: on_existing must be skip, fail, or replace`, 0)
end

return ConflictPolicy
