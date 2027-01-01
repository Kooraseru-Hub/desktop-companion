-- hosts/linux/targets/ci.luau
--!strict

const Fs = require("@lune/fs")
const Process = require("@lune/process")
const Serde = require("@lune/serde")
const Linux = require("./build")

const policy = Process.env.CI_HOST_POLICY or "hosts/linux/targets/x86_64/target.json"
const configuration = Serde.decode("json", Fs.readFile(policy))
assert(type(configuration) == "table" and configuration.schemaVersion == 1, "invalid target descriptor: " .. policy)
const platform = Process.env.CI_CONTAINER_PLATFORM
	or (type(configuration.nativeBuild) == "table" and configuration.nativeBuild.containerPlatform)
assert(type(platform) == "string" and platform ~= "", "missing Linux container platform in " .. policy)
Linux.Run(platform)
