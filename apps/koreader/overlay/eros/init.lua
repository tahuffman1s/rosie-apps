--[[
eros: start-up hook of the KOReader app (rosie-apps, apps/koreader).

LuaJIT runs this file before reader.lua: the launcher sets LUA_INIT=@eros/init.lua.
KOReader finds out what it runs on in frontend/device.lua, which knows nothing of eros.
Rather than change that file (a change to carry along with every upstream release), the
answer is put where `require("device")` looks first. Nothing else of KOReader is touched:
the device layer is in frontend/device/eros/, files that upstream does not have.
--]]

package.preload["device"] = function()
    local dev = require("device/eros/device")
    dev:init()
    return dev
end

-- reader.lua ends with os.exit(code, true): close the Lua state first, which also unloads
-- every library the FFI loaded. With the ARM build and the glibc this package brings, that
-- unloading ended in a segmentation fault when tried under qemu-arm (2026-12-25; not on
-- x86_64, and nobody has seen what a device does). By then KOReader has saved and closed
-- everything itself (Device:exit), so the state is not closed: the process just ends, as
-- a plain os.exit(code) does, and Rosie is not told of a crash that lost nothing.
local exit = os.exit
os.exit = function(code)
    io.stdout:flush()
    io.stderr:flush()
    exit(code, false)
end
