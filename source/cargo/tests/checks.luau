-- source/cargo/tests/checks.luau
--!strict

local Test = require("../../../ci/libraries/testing/test")

--# Modules

local CargoChecks = require("../checks")
local Serde = require("@lune/serde")

--# Helpers

local function execute(kind: string): boolean
	if kind == "diagnostics" then
		local diagnostic = {
			level = "warning",
			message = "unused import",
			code = { code = "unused_imports" },
			spans = {
				{ file_name = "source/example.rs", is_primary = false, line_start = 1, column_start = 1 },
				{ file_name = "source/example.rs", is_primary = true, line_start = 12, column_start = 3 },
			},
		}
		local findings =
			CargoChecks.Findings(Serde.encode("json", { reason = "compiler-message", message = diagnostic }), "")
		assert(#findings == 1 and findings[1].line == 12 and findings[1].column == 3)
		assert(findings[1].severity == "warning" and Test.DeepEqual(findings[1].diagnostic, diagnostic))
		local relative = CargoChecks.Findings(
			Serde.encode(
				"json",
				{ reason = "compiler-message", manifest_path = "C:/repo/package/Cargo.toml", message = diagnostic }
			),
			""
		)
		assert(relative[1].file == "C:/repo/package/source/example.rs")
		local formatted = CargoChecks.Findings("Diff in C:/repo/source/example.rs:42:\n", "")
		assert(#formatted == 1 and formatted[1].file == "C:/repo/source/example.rs" and formatted[1].line == 42)
	elseif kind == "runtime-format" then
		local arguments = CargoChecks.RuntimeArguments({
			"hosts/other/runtime/mod.rs",
			"hosts/example/runtime/mod.rs",
			"hosts/example/runtime/child.rs",
			"hosts/example/targets/custom/build.toml",
		})
		assert(#arguments == 5 and arguments[3] == "--check")
		assert(arguments[4] == "hosts/example/runtime/mod.rs" and arguments[5] == "hosts/other/runtime/mod.rs")
	elseif kind == "commands" then
		local formatting = CargoChecks.Arguments("format", nil, true)
		assert(table.find(formatting, "--check") and not table.find(formatting, "--message-format=json"))
		local lint = CargoChecks.Arguments("clippy", nil, true)
		assert(table.find(lint, "--all-targets") and table.find(lint, "--message-format=json"))
		assert(lint[#lint] == "warnings" and lint[#lint - 1] == "-D")
		local build = CargoChecks.Arguments("build", "aarch64-pc-windows-msvc")
		assert(table.find(build, "--release") and table.find(build, "aarch64-pc-windows-msvc"))
		assert(not table.find(CargoChecks.Arguments("test"), "--release"))
	else
		error("unknown Cargo provider fixture")
	end
	return true
end

--# Declaration

return Test.new({
	Name = "Cargo check provider",
	Execute = execute,
	Cases = {
		{
			Name = "Discover runtime formatting roots outside Cargo module traversal",
			Input = "runtime-format",
			Expected = true,
		},
		{ Name = "Preserve compiler spans and optional diagnostic locations", Input = "diagnostics", Expected = true },
		{ Name = "Share native Rust commands and compiler cache inputs", Input = "commands", Expected = true },
	},
})
