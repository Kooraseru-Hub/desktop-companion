-- hosts/linux/targets/build.luau
--!strict

const Fs = require("@lune/fs")
const Process = require("@lune/process")
const Resources = require("../../../source/packaging/resources")

local Linux = {}

--- Compute a safe parallel worker count using CI-Packages native worker budget when available.
local function workerCount(): string
	local probe = Process.exec("node", {
		"-e",
		"const os=require('node:os');const {workers}=require('./dependencies/managed/packages/ci-packages/native/cache.cjs');console.log(workers(os.availableParallelism(),os.totalmem(),2,2));",
	})
	if probe.ok then
		local value = probe.stdout:match("(%d+)")
		if value then
			return value
		end
	end
	return "2"
end

--- Build the Linux distribution using persistent host-mounted cache directories and stage factory resources.
function Linux.Run(platform: string)
	assert(platform == "linux/amd64", "unsupported Linux package platform: " .. platform)
	local docker = Process.exec("docker", { "info", "--format", "{{.OSType}}" })
	assert(docker.ok and docker.stdout:match("^linux%s*$"), "Linux packaging requires a Linux Docker engine")
	local buildx = Process.exec("docker", { "buildx", "version" })
	assert(buildx.ok, "Buildx is required to honor the Dockerfile-specific context exclusions")

	local pwd = Process.cwd:gsub("/+$", "")
	local stage = "build/results/builds/linux"
	local diagnosticsEnv = Process.env.CI_HOST_DIAGNOSTICS
	local diagnostics = if diagnosticsEnv and diagnosticsEnv ~= "" then diagnosticsEnv else "build/temp/linux-diagnostics"
	local jobsEnv = Process.env.CARGO_BUILD_JOBS
	local jobs = if jobsEnv and jobsEnv ~= "" then jobsEnv else workerCount()
	local image = "desktop-companion-toolchain:linux-amd64"

	-- Ensure persistent cache and output directories exist on the host before bind-mounting.
	for _, dir in {
		stage,
		diagnostics,
		"build/temp/cargo",
		"build/temp/qt-release",
		"build/temp/cmake/plasma",
		"build/temp/cargo-home/registry",
		"build/temp/cargo-home/git",
	} do
		Fs.writeDir(dir)
	end

	-- Build the source-independent toolchain image (Fedora + Rust + Qt + KWin + Plasma dev packages).
	local toolchain = Process.exec("docker", {
		"buildx",
		"build",
		"--platform",
		platform,
		"--target",
		"toolchain",
		"--load",
		"--progress=plain",
		"--file",
		"hosts/linux/targets/Dockerfile",
		"--tag",
		image,
		".",
	}, { stdio = "inherit" })
	assert(toolchain.ok, "Linux toolchain image build failed")

	local uidResult = Process.exec("id", { "-u" })
	local gidResult = Process.exec("id", { "-g" })
	local hostUid = uidResult.stdout:match("(%d+)") or "0"
	local hostGid = gidResult.stdout:match("(%d+)") or "0"

	-- Execute compilation with read-write host cache mounts so Cargo/Bevy, Qt, and Plasma persist across runs.
	local script = table.concat({
		"set -euo pipefail",
		"now_ms() { date +%s%3N; }",
		"t_total=$(now_ms)",
		"t0=$(now_ms)",
		"cargo --config source/cargo/config.toml fmt --manifest-path source/cargo/Cargo.toml --all --check",
		"find hosts -path '*/runtime/mod.rs' -type f -exec rustfmt --edition 2024 --check {} +",
		"t_fmt=$(( $(now_ms) - t0 ))",
		"t0=$(now_ms)",
		"cargo --config source/cargo/config.toml test --locked --manifest-path source/cargo/Cargo.toml --workspace --release",
		"t_test=$(( $(now_ms) - t0 ))",
		"t0=$(now_ms)",
		"cargo --config source/cargo/config.toml clippy --locked --manifest-path source/cargo/Cargo.toml --workspace --all-targets --release -- -D warnings",
		"t_clippy=$(( $(now_ms) - t0 ))",
		"t0=$(now_ms)",
		"cargo --config source/cargo/config.toml build --locked --manifest-path source/cargo/Cargo.toml --release --bin desktop-companion",
		"t_build=$(( $(now_ms) - t0 ))",
		"mkdir -p /workspace/build/results/bin",
		"cp /workspace/build/temp/cargo/release/desktop-companion /workspace/build/results/bin/desktop-companion",
		"t0=$(now_ms)",
		"cmake -S source/qt -B build/temp/qt-release -G Ninja -DCMAKE_BUILD_TYPE=Release -DDC_BUILD_KWIN_GLASS=ON",
		"cmake --build build/temp/qt-release --parallel \"$CARGO_BUILD_JOBS\"",
		"ctest --test-dir build/temp/qt-release --output-on-failure",
		"cmake -S source/qt -B build/temp/qt-release -DBUILD_TESTING=OFF",
		"cmake --build build/temp/qt-release --parallel \"$CARGO_BUILD_JOBS\"",
		"cmake --install build/temp/qt-release --prefix /workspace/build/results --component management",
		"cmake --install build/temp/qt-release --prefix /workspace/build/results --component setup",
		"t_qt=$(( $(now_ms) - t0 ))",
		"t0=$(now_ms)",
		"cmake -S hosts/linux/desktops/plasma -B build/temp/cmake/plasma -G Ninja -DCMAKE_BUILD_TYPE=Release",
		"cmake --build build/temp/cmake/plasma --parallel \"$CARGO_BUILD_JOBS\"",
		"cp -a build/temp/cmake/plasma/companion-cursor /workspace/build/results/bin/companion-cursor",
		"mkdir -p /workspace/build/results/plasma",
		"rm -rf /workspace/build/results/plasma/package",
		"cp -a build/temp/cmake/plasma/package /workspace/build/results/plasma/package",
		"install -m755 hosts/linux/desktops/plasma/control.sh /workspace/build/results/bin/desktop-companion-control",
		"t_plasma=$(( $(now_ms) - t0 ))",
		"printf '{\"format\":{\"ok\":true,\"elapsedMs\":%s},\"test\":{\"ok\":true,\"elapsedMs\":%s},\"clippy\":{\"ok\":true,\"elapsedMs\":%s},\"build\":{\"ok\":true,\"elapsedMs\":%s},\"qt\":{\"ok\":true,\"elapsedMs\":%s},\"plasma\":{\"ok\":true,\"elapsedMs\":%s},\"workers\":%s}\\n' \"$t_fmt\" \"$t_test\" \"$t_clippy\" \"$t_build\" \"$t_qt\" \"$t_plasma\" \"$CARGO_BUILD_JOBS\" > /workspace/build/diagnostics/cargo-operations.json",
		"chown -R \"$HOST_UID:$HOST_GID\" /workspace/build/results /workspace/build/diagnostics /workspace/build/temp/cargo /workspace/build/temp/qt-release /workspace/build/temp/cmake/plasma /opt/cargo/registry /opt/cargo/git",
		"printf '[linux-build] jobs=%s fmt=%sms test=%sms clippy=%sms build=%sms qt=%sms plasma=%sms total=%sms\\n' \"$CARGO_BUILD_JOBS\" \"$t_fmt\" \"$t_test\" \"$t_clippy\" \"$t_build\" \"$t_qt\" \"$t_plasma\" \"$(( $(now_ms) - t_total ))\"",
	}, "\n")

	local result = Process.exec("docker", {
		"run",
		"--rm",
		"--platform",
		platform,
		"-e",
		"CARGO_TARGET_DIR=/workspace/build/temp/cargo",
		"-e",
		"CARGO_BUILD_JOBS=" .. jobs,
		"-e",
		"HOST_UID=" .. hostUid,
		"-e",
		"HOST_GID=" .. hostGid,
		"-v",
		pwd .. "/source:/workspace/source:ro",
		"-v",
		pwd .. "/hosts:/workspace/hosts:ro",
		"-v",
		pwd .. "/plugins:/workspace/plugins:ro",
		"-v",
		pwd .. "/content:/workspace/content:ro",
		"-v",
		pwd .. "/dependencies/vendor/liquid-rust:/workspace/dependencies/vendor/liquid-rust:ro",
		"-v",
		pwd .. "/build/temp/cargo:/workspace/build/temp/cargo",
		"-v",
		pwd .. "/build/temp/qt-release:/workspace/build/temp/qt-release",
		"-v",
		pwd .. "/build/temp/cmake/plasma:/workspace/build/temp/cmake/plasma",
		"-v",
		pwd .. "/build/temp/cargo-home/registry:/opt/cargo/registry",
		"-v",
		pwd .. "/build/temp/cargo-home/git:/opt/cargo/git",
		"-v",
		pwd .. "/" .. stage .. ":/workspace/build/results",
		"-v",
		pwd .. "/" .. diagnostics .. ":/workspace/build/diagnostics",
		image,
		"bash",
		"-c",
		script,
	}, { stdio = "inherit" })
	assert(result.ok, "Linux distribution build failed")
	Resources.Stage(".", stage .. "/share/desktop-companion/resources")
end

return Linux
