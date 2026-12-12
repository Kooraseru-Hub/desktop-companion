-- source/packaging/linux-resources.luau
--!strict

local Process = require("@lune/process")
local Resources = require("./resources")

local destination = assert(Process.args[1], "supply the Plasma package staging directory")
Resources.Stage(".", destination .. "/share/desktop-companion/resources")
