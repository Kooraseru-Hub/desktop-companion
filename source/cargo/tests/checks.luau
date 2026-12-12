-- source/cargo/tests/checks.luau
--!strict

local Test = require("../../../libraries/testing/test")

--# Modules

local CargoChecks = require("../checks")
local Serde = require("@lune/serde")
local Task = require("@lune/task")
local Fs = require("@lune/fs")
local Process = require("@lune/process")
local Hosts = require("@registry/hosts")

--# Helpers

--- Exercise the compiler contract and compare its structured result.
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
		local repeated = Serde.encode("json", { reason = "compiler-message", message = diagnostic })
		assert(#CargoChecks.Findings(`{repeated}\n{repeated}`, "") == 1, "identical target diagnostics were duplicated")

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
	elseif kind == "artifacts" then
		local function event(name: string, path: string): string
			return Serde.encode(
				"json",
				{ reason = "compiler-artifact", executable = path, target = { name = name, kind = { "bin" } } }
			)
		end
		local output = `{event("tool", "changed/tool.exe")}\n{event("renamed-app", "arbitrary/cache/output.exe")}`
		assert(CargoChecks.Executable(output, "renamed-app") == "arbitrary/cache/output.exe")
		assert(not pcall(CargoChecks.Executable, output, "missing-app"))
		assert(not pcall(CargoChecks.Executable, `{output}\n{event("renamed-app", "other/output.exe")}`, "renamed-app"))
	elseif kind == "artifact-protocol" then
		local root = "build/temp/tests/cargo-artifact-protocol"
		assert(not Fs.isDir(root), "artifact fixture directory already exists")
		Fs.writeDir(root)
		local ok, failure = pcall(function()
			Fs.writeFile(
				`{root}/Cargo.toml`,
				'[package]\nname="artifact-protocol"\nversion="0.0.0"\nedition="2024"\n[workspace]\n[[bin]]\nname="renamed-program"\npath="entry.rs"\n'
			)
			Fs.writeFile(`{root}/entry.rs`, "fn main() {}\n")
			local hosts, matrix = Hosts.Read()
			local declaration, target = Hosts.Resolve(hosts, matrix, "native", Process.os, CargoChecks.Architecture())
			local host = Hosts.Load(declaration.entry)
			local environment = if host.Toolchain then host.Toolchain(target) else {}
			local prior: string? = nil
			-- Build into two different directories to exercise Cargo's reported path after an output move.
			for _, directory in { "first-output", "moved-output" } do
				environment.CARGO_TARGET_DIR = `{Process.cwd:gsub("[/\\]+$", "")}/{root}/{directory}`
				local execution = Process.exec(
					"cargo",
					{ "build", "--manifest-path", `{root}/Cargo.toml`, "--message-format=json-render-diagnostics" },
					{ env = environment }
				)
				assert(execution.ok, execution.stderr)
				local artifact = CargoChecks.Executable(execution.stdout, "renamed-program")
				assert(
					Fs.isFile(artifact) and artifact ~= prior,
					"compiler output was reconstructed instead of discovered"
				)
				prior = artifact
			end
		end)
		Fs.removeDir(root)
		assert(ok, tostring(failure))
	elseif kind == "runtime-format" then
		local arguments = CargoChecks.RuntimeArguments({
			"hosts/other/runtime/mod.rs",
			"hosts/example/runtime/mod.rs",
			"hosts/example/runtime/child.rs",
			"hosts/example/targets/custom/build.toml",
		})
		assert(#arguments == 5 and arguments[3] == "--check")
		assert(arguments[4] == "hosts/example/runtime/mod.rs" and arguments[5] == "hosts/other/runtime/mod.rs")

	elseif kind == "pipeline" then
		local formatting, compiled = false, false
		local sequence = {}
		CargoChecks.Pipeline(false, function(operation, release)
			assert(operation ~= "check", "Clippy and tests already check the compiler")
			-- Hold formatting open until the compile lane finishes to prove the two lanes overlap.
			if operation == "format" then
				assert(not release)
				formatting = true
				local deadline = os.clock() + 2
				while not compiled and os.clock() < deadline do
					Task.wait(0.001)
				end
				assert(compiled, "compiled lane did not complete concurrently")
			else
				assert(release, "compiled CI operations must share the release profile")
				assert(formatting, "formatting must execute concurrently")
				table.insert(sequence, operation)
				if operation == "build" then
					compiled = true
				end
			end
		end)
		assert(compiled and table.concat(sequence, ",") == "test,clippy,build")
		local drained = false
		local ok = pcall(CargoChecks.Pipeline, false, function(operation)
			if operation == "test" then
				error("verification failed")
			elseif operation == "build" then
				drained = true
			end
		end)
		assert(not ok and drained, "independent checks must drain after a failure")
		local development = {}
		CargoChecks.Pipeline(true, function(operation, release)
			assert(not release)
			if operation ~= "format" then
				table.insert(development, operation)
			end
		end)
		assert(table.concat(development, ",") == "test,clippy,build")
	elseif kind == "commands" then
		local formatting = CargoChecks.Arguments("format", nil, true)
		assert(table.find(formatting, "--check") and not table.find(formatting, "--message-format=json"))
		local lint = CargoChecks.Arguments("clippy", nil, true)
		assert(table.find(lint, "--all-targets") and table.find(lint, "--message-format=json"))
		assert(lint[#lint] == "warnings" and lint[#lint - 1] == "-D")
		local build = CargoChecks.Arguments("build", "aarch64-pc-windows-msvc")
		assert(table.find(build, "--release") and table.find(build, "aarch64-pc-windows-msvc"))
		assert(not table.find(CargoChecks.Arguments("test"), "--release"))
		local operations: { CargoChecks.Operation } = { "test", "clippy" }
		for _, operation in operations do
			local arguments = CargoChecks.Arguments(operation, "aarch64-pc-windows-msvc", nil, true)
			assert(table.find(arguments, "--release") and table.find(arguments, "aarch64-pc-windows-msvc"))
		end
		assert(table.find(build, "--timings"))
	else
		error("unknown Cargo provider fixture")
	end
	return true
end

--# Declaration

return Test.new({
	Registration = { Id = "rust.provider.tests", Group = "Native checks", Kind = "test" },
	Name = "Cargo check provider",
	Execute = execute,
	Cases = {
		{
			Name = "Consume real compiler artifacts across changed output directories",
			Input = "artifact-protocol",
			Expected = true,
		},
		{
			Name = "Use compiler-reported artifacts after renaming or moving outputs",
			Input = "artifacts",
			Expected = true,
		},
		{ Name = "Share a compiled profile, run independent formatting asynchronously and drain failures", Input = "pipeline", Expected = true },
		{
			Name = "Discover runtime formatting roots outside Cargo module traversal",
			Input = "runtime-format",
			Expected = true,
		},
		{ Name = "Preserve compiler spans and optional diagnostic locations", Input = "diagnostics", Expected = true },
		{ Name = "Share native Rust commands and compiler cache inputs", Input = "commands", Expected = true },
	},
})
