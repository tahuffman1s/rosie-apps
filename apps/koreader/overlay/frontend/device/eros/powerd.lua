--[[
Battery and frontlight on eros, through the kernel's sysfs files.

  battery     /sys/class/power_supply/axp20x-battery/{capacity,status}
              (the AXP227 power chip, mainline driver axp20x_battery)
  frontlight  /sys/class/backlight/<bank>/{brightness,max_brightness}
              (TI LM3630A, mainline driver lm3630a_bl: one backlight device per LED
              string. The board file names them "frontlight-a" and "frontlight-b";
              without labels the driver calls them "lm3630a_leda" and "lm3630a_ledb".)

The two strings are the warm and the cold LEDs: bank A is the warm one (seen on the
device 2026-12-08, the other way round warmth was reversed); EROS_FL_SWAP=1 swaps them.

The chip runs in exponential mode: code c (4..255; below 4 the string is off) drives
    I = I_fs * 0.85^(44 - (c + 1) / 5.8181)
so the arithmetic is done in current, not in codes. Brightness (0..100) sets the total
current on the same exponential scale as the chip (1 is the lowest code, 100 the
highest), and warmth (0..100) shares that current between the strings:

    warm = total * warmth / 100      cold = total * (100 - warmth) / 100

each turned back into a code and capped at the bank's max_brightness. So warmth no
longer changes brightness, which splitting the codes did.

The same arithmetic as Rosie's own (crates/rosie-platform/src/eros/light.rs), so a level
set here reads the same in Rosie's quick settings and the other way round.

The directories can be moved with EROS_BACKLIGHT_DIR and EROS_POWER_SUPPLY_DIR, which
is how apps/koreader/sim.sh points this file at a fake sysfs.
--]]

local BasePowerD = require("device/generic/powerd")
local lfs = require("libs/libkoreader-lfs")
local logger = require("logger")

local backlight_dir = os.getenv("EROS_BACKLIGHT_DIR") or "/sys/class/backlight"
local supply_dir = os.getenv("EROS_POWER_SUPPLY_DIR") or "/sys/class/power_supply"

local ErosPowerD = BasePowerD:new{
    fl_min = 0,
    fl_max = 100,
    fl_warmth_min = 0,
    fl_warmth_max = 100,

    capacity_file = nil,
    status_file = nil,
    -- { brightness = path, max = number } per LED string, or nil
    cold = nil,
    warm = nil,

    hw_intensity = 0,
    hw_warmth = 0,
}

local function exists(path)
    return lfs.attributes(path, "mode") ~= nil
end

local function writeNumber(path, value)
    local f = io.open(path, "w")
    if not f then
        logger.warn("eros powerd: cannot write", path)
        return false
    end
    f:write(tostring(value), "\n")
    f:close()
    return true
end

-- LM3630A exponential dimming (see the header).
local LN_STEP = math.log(0.85)
local CODE_MIN, CODE_MAX = 4, 255

local function codeToCurrent(code)
    if not code or code < CODE_MIN then return 0 end
    return 0.85 ^ (44 - (code + 1) / 5.8181)
end

local function currentToCode(current, max)
    if current <= 0 then return 0 end
    local code = math.floor(5.8181 * (44 - math.log(current) / LN_STEP) - 1 + 0.5)
    if code < CODE_MIN then return 0 end
    return math.min(code, max or CODE_MAX, CODE_MAX)
end

local CURRENT_MIN = codeToCurrent(CODE_MIN)

-- Brightness 0..100 <-> total current (1 = full scale of one string).
local function levelToCurrent(level)
    if level <= 0 then return 0 end
    return CURRENT_MIN ^ (1 - level / 100)
end

local function currentToLevel(current)
    if current <= 0 then return 0 end
    local level = math.floor(100 * (1 - math.log(current) / math.log(CURRENT_MIN)) + 0.5)
    return math.max(1, math.min(100, level))
end

-- The two LED strings, in the order (A, B).
local function findBanks(read_int)
    local a, b
    if lfs.attributes(backlight_dir, "mode") ~= "directory" then return nil, nil end
    local names = {}
    for name in lfs.dir(backlight_dir) do
        if name ~= "." and name ~= ".." and exists(backlight_dir .. "/" .. name .. "/brightness") then
            table.insert(names, name)
        end
    end
    table.sort(names)
    for _, name in ipairs(names) do
        local bank = {
            name = name,
            brightness = backlight_dir .. "/" .. name .. "/brightness",
            max = read_int(backlight_dir .. "/" .. name .. "/max_brightness"),
        }
        if not bank.max or bank.max <= 0 then bank.max = 255 end
        local lower = name:lower()
        if lower:match("%-a$") or lower:match("leda$") then
            a = a or bank
        elseif lower:match("%-b$") or lower:match("ledb$") then
            b = b or bank
        elseif not a then
            a = bank
        elseif not b then
            b = bank
        end
    end
    return a, b
end

function ErosPowerD:init()
    local battery = supply_dir .. "/axp20x-battery"
    if not exists(battery) and lfs.attributes(supply_dir, "mode") == "directory" then
        -- Another name for the same thing: take the first supply that is a battery.
        for name in lfs.dir(supply_dir) do
            if name ~= "." and name ~= ".." and self:read_str_file(supply_dir .. "/" .. name .. "/type") == "Battery" then
                battery = supply_dir .. "/" .. name
                break
            end
        end
    end
    self.capacity_file = battery .. "/capacity"
    self.status_file = battery .. "/status"

    if not self.device:hasFrontlight() then return end
    local a, b = findBanks(function(path) return self:read_int_file(path) end)
    if os.getenv("EROS_FL_SWAP") == "1" then a, b = b, a end
    self.warm, self.cold = a, b
    if not (a or b) then
        logger.warn("eros powerd: no frontlight in", backlight_dir)
        return
    end

    -- Where the light stands now: the kernel keeps it, and Rosie's quick settings may
    -- have changed it.
    local cold = self.cold and codeToCurrent(self:read_int_file(self.cold.brightness)) or 0
    local warm = self.warm and codeToCurrent(self:read_int_file(self.warm.brightness)) or 0
    local total = cold + warm
    self.hw_intensity = currentToLevel(total)
    if total > 0 then
        self.hw_warmth = math.floor(warm / total * 100 + 0.5)
    else
        self.hw_warmth = G_reader_settings and G_reader_settings:readSetting("frontlight_warmth") or 0
    end
end

function ErosPowerD:_apply()
    local total = levelToCurrent(self.hw_intensity)
    local share = self.warm and self.cold and self.hw_warmth / 100 or (self.warm and 1 or 0)
    if self.cold then
        writeNumber(self.cold.brightness, currentToCode(total * (1 - share), self.cold.max))
    end
    if self.warm then
        writeNumber(self.warm.brightness, currentToCode(total * share, self.warm.max))
    end
end

ErosPowerD._codeToCurrent = codeToCurrent
ErosPowerD._currentToCode = currentToCode

function ErosPowerD:frontlightIntensityHW()
    return self.hw_intensity
end

function ErosPowerD:frontlightWarmthHW()
    return self.hw_warmth
end

function ErosPowerD:setIntensityHW(intensity)
    self.hw_intensity = intensity
    self:_apply()
    self:_decideFrontlightState()
end

function ErosPowerD:setWarmthHW(warmth)
    self.hw_warmth = warmth
    self:_apply()
end

function ErosPowerD:getCapacityHW()
    return self:read_int_file(self.capacity_file)
end

function ErosPowerD:isChargingHW()
    return self:read_str_file(self.status_file) == "Charging"
end

function ErosPowerD:isChargedHW()
    return self:read_str_file(self.status_file) == "Full"
end

--- The light off for a sleep, and back as it was after it. The codes are written
-- directly: KOReader's own idea of the light is left alone.
function ErosPowerD:lightsOff()
    self._asleep = {}
    for _, bank in pairs({ cold = self.cold, warm = self.warm }) do
        local code = self:read_int_file(bank.brightness)
        if code and code > 0 then
            table.insert(self._asleep, { bank = bank, code = code })
            writeNumber(bank.brightness, 0)
        end
    end
end

function ErosPowerD:lightsRestore()
    for _, was in ipairs(self._asleep or {}) do
        writeNumber(was.bank.brightness, was.code)
    end
    self._asleep = nil
end

function ErosPowerD:saveSettings()
    if not self.device:hasFrontlight() then return end
    G_reader_settings:saveSetting("frontlight_intensity", self.fl_intensity)
    G_reader_settings:saveSetting("is_frontlight_on", self.is_fl_on)
    if self.fl_warmth then
        G_reader_settings:saveSetting("frontlight_warmth", self.fl_warmth)
    end
end

return ErosPowerD
