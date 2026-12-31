-- source/packaging/linux-ci.luau
--!strict

const Fs = require("@lune/fs")
const Process = require("@lune/process")
const Serde = require("@lune/serde")
const Linux = require("../../hosts/linux/build")

const policy = Process.env.CI_HOST_POLICY or "hosts/linux/targets/x86_64/build.toml"
const configuration = Serde.decode("toml", Fs.readFile(policy))
assert(type(configuration) == "table" and type(configuration.platform) == "string", "missing Linux build platform")
Linux.Run(configuration.platform)
