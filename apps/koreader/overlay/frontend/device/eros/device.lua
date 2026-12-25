--[[
KOReader's device layer for eros: the PocketBook InkPad Lite (PB970) running the eros
kernel and root filesystem, where KOReader is an app started by Rosie (rosie-apps,
apps/koreader). Everything goes through plain Linux interfaces.

  screen      /dev/fb0 of the eros e-ink driver          device/eros/framebuffer.lua
  input       /dev/input/event*, Rosie's input node      device/eros/input.lua
  light,      sysfs                                      device/eros/powerd.lua
  battery
  keyboard    Rosie's own, drawn by Rosie over the app   device/eros/softkeyboard.lua

Chosen by eros/init.lua (the launcher's LUA_INIT), not by frontend/device.lua.

What an app owes Rosie (docs/apps.md in the rosie repository), and where it is done:

  Home leaves the app                 the key is taken here and becomes KOReader's "Exit"
  Power sleeps                        KOReader's own sleep screen, then suspend() below
  leave within 2 s of SIGTERM         input.lua reads the signal; "Exit" as for Home
  the top 40 rows are Rosie's         input.lua does not pass on a touch that begins there
  Wi-Fi, the clock, power off         Rosie's (quick settings: swipe down from the top
                                      edge). KOReader has no switch for them here and
                                      takes the network as it finds it.

Environment (all optional; the paths are for the simulator, apps/koreader/sim.sh):
  EROS_FB_DEV          framebuffer device (default /dev/fb0)
  EROS_INPUT_DIR       where the event devices are (default /dev/input)
  EROS_TOUCH           corrections to touch positions, comma separated:
                       swap, mirror_x, mirror_y (default: none)
  EROS_POWER_STATE     the kernel's sleep file (default /sys/power/state)
  EROS_SLEEP_HOOK      run with "pre" before and "post" after a sleep
                       (default /usr/sbin/eros-sleep)
  ROSIE_BOOKS          the books root, KOReader's home folder (default /mnt/ext1)
  ROSIE_KEYBOARD       Rosie's keyboard requests (a FIFO); without it there is no
                       on-screen keyboard
  EROS_TEST_INPUT      for apps/koreader/smoke.sh: when set, key 1 of Rosie's keyboard
                       (`soft 1`, a key Rosie has not) opens a text field; with
                       EROS_TEST_ROTATION=n the screen is turned to n first
--]]

local Generic = require("device/generic/device")
local ffi = require("ffi")
local lfs = require("libs/libkoreader-lfs")
local logger = require("logger")
local C = ffi.C

require("ffi/posix_h")
require("ffi/linux_input_h")

local function yes() return true end
local function no() return false end

local function env(name, default)
    local v = os.getenv(name)
    if v == nil or v == "" then return default end
    return v
end

local INPUT_DIR = env("EROS_INPUT_DIR", "/dev/input")
local POWER_STATE = env("EROS_POWER_STATE", "/sys/power/state")
local SLEEP_HOOK = env("EROS_SLEEP_HOOK", "/usr/sbin/eros-sleep")

local function exists(path)
    return lfs.attributes(path, "mode") ~= nil
end

local Eros = Generic:extend{
    model = "PB970",
    isEros = yes,
    -- Updates come from Rosie's App Store, as a new package.
    hasOTAUpdates = no,
    isTouchDevice = yes,
    hasMultitouch = yes,
    hasKeys = yes,
    hasFrontlight = yes,
    hasNaturalLight = yes,
    -- Rosie's: see the header.
    hasWifiToggle = no,
    hasWifiManager = no,
    canReboot = no,
    canPowerOff = no,
    canSuspend = yes,
    canStandby = no,
    supportsScreensaver = yes,
    display_dpi = 150,
    -- The framebuffer is the panel as it is wired, 1200 wide; the device is held with
    -- the 825 side up. KOReader turns its drawing a quarter turn (ffi/framebuffer.lua).
    isAlwaysPortrait = yes,
    canHWInvert = no,
    home_dir = env("ROSIE_BOOKS", "/mnt/ext1"),
}

-- Linux key codes to KOReader's names: Rosie's own table (KEY_TABLE in
-- crates/rosie-platform/src/eros/input.rs), which is also what Rosie sends for a USB
-- keyboard and the mouse wheel. The page keys are the two bezel keys. The two Home codes
-- are not in it: Home leaves the app (see Eros:init).
-- settings/event_map.lua (KOReader's own mechanism) overrides any of these.
local KEY_HOME_A, KEY_HOME_B = 114, 102
local event_map = {
    [109] = "LPgBack",   -- KEY_PAGEDOWN
    [115] = "LPgBack",
    [402] = "LPgBack",
    [104] = "LPgFwd",    -- KEY_PAGEUP
    [403] = "LPgFwd",
    [139] = "Menu",
    [158] = "Back",
    [28]  = "Press",     -- KEY_ENTER
    [116] = "Power",
}

-- Touch positions arrive in portrait coordinates already (the kernel's touch node flips
-- and swaps them). EROS_TOUCH is Rosie's setting for the case that this is wrong.
local function touchAdjust(spec, width, height)
    local swap = spec:find("swap", 1, true) ~= nil
    local mirror_x = spec:find("mirror_x", 1, true) ~= nil
    local mirror_y = spec:find("mirror_y", 1, true) ~= nil
    if not (swap or mirror_x or mirror_y) then return nil end
    local X, Y = C.ABS_MT_POSITION_X, C.ABS_MT_POSITION_Y
    return function(_, ev)
        if ev.type ~= C.EV_ABS then return end
        if swap then
            if ev.code == X then ev.code = Y elseif ev.code == Y then ev.code = X end
        end
        if mirror_x and ev.code == X then
            ev.value = width - 1 - ev.value
        elseif mirror_y and ev.code == Y then
            ev.value = height - 1 - ev.value
        end
    end
end

function Eros:init()
    self.screen = require("device/eros/framebuffer"):new{
        device = self,
        debug = logger.dbg,
        device_node = env("EROS_FB_DEV", "/dev/fb0"),
        is_always_portrait = self.isAlwaysPortrait(),
    }

    self.powerd = require("device/eros/powerd"):new{ device = self }

    local backend = require("device/eros/input")
    self.input = require("device/input"):new{
        device = self,
        -- Given here, frontend/device/input.lua does not go looking for a backend.
        input = backend,
        event_map = event_map,
    }

    -- Every event device there is: touch, the two kinds of keys, the power key, and
    -- Rosie's own node. They are told apart by what they send, not by their numbers.
    local names = {}
    if lfs.attributes(INPUT_DIR, "mode") == "directory" then
        for name in lfs.dir(INPUT_DIR) do
            local n = name:match("^event(%d+)$")
            if n then table.insert(names, { tonumber(n), name }) end
        end
    end
    table.sort(names, function(a, b) return a[1] < b[1] end)
    local opened = 0
    for _, entry in ipairs(names) do
        local path = INPUT_DIR .. "/" .. entry[2]
        local ok, err = pcall(self.input.open, self.input, path)
        if ok then
            opened = opened + 1
        else
            logger.warn("eros:", err)
        end
    end
    if opened == 0 then
        logger.warn("eros: no input device could be opened in", INPUT_DIR)
    end

    local adjust = touchAdjust(env("EROS_TOUCH", ""), self.screen:getWidth(), self.screen:getHeight())
    if adjust then
        self.input:registerEventAdjustHook(adjust)
    end

    -- Home leaves the app, on the key going down. The key itself is not passed on.
    self.input:registerEventAdjustHook(function(_, ev)
        if ev.type == C.EV_KEY and (ev.code == KEY_HOME_A or ev.code == KEY_HOME_B) then
            if ev.value == 1 then self:leave() end
            ev.code = 0 -- KEY_RESERVED: no key
        end
    end)
    backend.term_handler = function() self:leave() end
    if not backend.watchTerm() then
        logger.warn("eros: SIGTERM cannot be read; it will end KOReader without saving")
    end

    -- The on-screen keyboard is Rosie's; KOReader's own is never drawn.
    require("device/eros/softkeyboard").install(backend)

    Generic.init(self)
end

--- Saves and closes KOReader, as "Exit" in its menu does.
function Eros:leave()
    if self._leaving then return end
    self._leaving = true
    local UIManager = require("ui/uimanager")
    local Event = require("ui/event")
    UIManager:nextTick(function()
        -- Asleep: the sleep screen goes first, and no suspend follows.
        if self.screen_saver_mode then
            UIManager:unschedule(self.suspend)
            pcall(function() require("ui/screensaver"):close() end)
        end
        -- The reader or the file browser closes what it has open, then calls this.
        UIManager:broadcastEvent(Event:new("Exit", function() UIManager:quit(0) end))
        -- Should nothing have answered: leave anyway, inside Rosie's two seconds.
        UIManager:scheduleIn(1, function() UIManager:quit(0) end)
    end)
end

-- ---------------------------------------------------------------------------
-- Sleep. The Power key shows KOReader's sleep screen (onPowerEvent of the generic
-- device), which then calls suspend(). Writing "freeze" to the kernel's sleep file
-- returns when the device has woken again, so the waking up is done here too.

local function now_s()
    local ts = ffi.new("struct timespec")
    C.clock_gettime(C.CLOCK_MONOTONIC, ts)
    return tonumber(ts.tv_sec) + tonumber(ts.tv_nsec) / 1e9
end

function Eros:setEventHandlers(uimgr)
    self:testInput(uimgr)
    uimgr.event_handlers.Suspend = function()
        self:onPowerEvent("Suspend")
    end
    uimgr.event_handlers.Resume = function()
        self:onPowerEvent("Resume")
    end
    uimgr.event_handlers.PowerPress = function() end
    uimgr.event_handlers.PowerRelease = function()
        -- The press that woke the device is not a request to sleep again.
        if self._woke_at and now_s() - self._woke_at < 1.5 then return end
        self:onPowerEvent("Power")
    end
end

-- The smoke test's text field (see EROS_TEST_INPUT in the header): a way to have the
-- keyboard come up that does not depend on where upstream puts things in its menus.
function Eros:testInput(uimgr)
    if not os.getenv("EROS_TEST_INPUT") then return end
    local backend = self.input.input
    local keys = backend.soft_key_handler
    backend.soft_key_handler = function(code)
        if code ~= 1 then return keys(code) end
        uimgr:nextTick(function()
            local Event = require("ui/event")
            local InputDialog = require("ui/widget/inputdialog")
            local turn = tonumber(os.getenv("EROS_TEST_ROTATION") or "")
            if turn then
                uimgr:broadcastEvent(Event:new("SetRotationMode", turn))
            end
            local dialog
            dialog = InputDialog:new{
                title = "eros test",
                input = "",
                buttons = { { {
                    text = "Close",
                    callback = function()
                        io.write("eros test: typed [", dialog:getInputText(), "]\n")
                        io.flush()
                        uimgr:close(dialog)
                    end,
                } } },
            }
            uimgr:show(dialog)
            dialog:onShowKeyboard()
        end)
    end
end

local function sleepWord()
    local f = io.open(POWER_STATE, "r")
    if not f then return nil end
    local offered = f:read("*a") or ""
    f:close()
    for word in offered:gmatch("%S+") do
        if word == "freeze" then return "freeze" end
    end
    for word in offered:gmatch("%S+") do
        if word == "mem" then return "mem" end
    end
    return nil
end

function Eros:suspend()
    local UIManager = require("ui/uimanager")
    local word = sleepWord()
    if word then
        -- The sleep screen has to be on the panel before the panel loses its power.
        self.screen:waitForAll()
        self.powerd:lightsOff()
        -- The Wi-Fi card's driver hangs the resume: the system's hook takes it down first.
        local hook = exists(SLEEP_HOOK)
        if hook then os.execute(SLEEP_HOOK .. " pre") end
        C.sync()
        -- EBUSY: a driver refused; Rosie tries a few times too.
        for _ = 1, 5 do
            local f = io.open(POWER_STATE, "w")
            if not f then break end
            f:setvbuf("no")
            local ok = f:write(word)
            f:close()
            if ok then break end
            C.usleep(200 * 1000)
        end
        if hook then os.execute(SLEEP_HOOK .. " post") end
        self.powerd:lightsRestore()
        self.input.input.drain()
    else
        logger.warn("eros: this kernel offers no sleep in", POWER_STATE)
    end
    self._woke_at = now_s()
    UIManager:nextTick(function()
        if self.screen_saver_mode then
            self:onPowerEvent("Resume")
        end
    end)
end

function Eros:resume() end

function Eros:saveSettings()
    self.powerd:saveSettings()
end

-- ---------------------------------------------------------------------------
-- The network is Rosie's to switch. KOReader is told what there is.

function Eros:initNetworkManager(NetworkMgr)
    function NetworkMgr:getNetworkInterfaceName()
        return "wlan0"
    end
end

return Eros
