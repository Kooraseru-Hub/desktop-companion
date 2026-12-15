-- source/packaging/linux-resources.luau
--!strict

const Process = require("@lune/process")
const Resources = require("./resources")

const destination = assert(Process.args[1], "supply the Plasma package staging directory")
Resources.Stage(".", destination .. "/share/desktop-companion/resources")
