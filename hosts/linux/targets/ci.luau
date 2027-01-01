-- hosts/linux/targets/ci.luau
--!strict

const Fs = require("@lune/fs")
const Process = require("@lune/process")
const Serde = require("@lune/serde")
const Linux = require("./build")

type TargetDescriptor = {
	schemaVersion: number,
	nativeBuild: { containerPlatform: string? }?,
}

const policy = Process.env.CI_HOST_POLICY or "hosts/linux/targets/x86_64/target.json"
const decoded = Serde.decode("json", Fs.readFile(policy))
assert(type(decoded) == "table", "invalid target descriptor: " .. policy)
const configuration: TargetDescriptor = decoded :: TargetDescriptor
assert(configuration.schemaVersion == 1, "unsupported target schemaVersion in " .. policy)
const nativeBuild = configuration.nativeBuild
const platform = Process.env.CI_CONTAINER_PLATFORM
	or (if type(nativeBuild) == "table" then nativeBuild.containerPlatform else nil)
assert(type(platform) == "string" and platform ~= "", "missing Linux container platform in " .. policy)
Linux.Run(platform)
