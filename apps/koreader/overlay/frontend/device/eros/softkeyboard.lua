--[[
Rosie's on-screen keyboard instead of KOReader's.

Rosie owns the on-screen keyboard of every app: it draws it over the app, shows the
pressed key, keeps Shift and the symbol pages, and sends what was typed
(crates/rosie-app/src/keyboard.rs and "The on-screen keyboard" in docs/apps.md of the
rosie repository). The app's part:

  * write `show <top> <cursor keys 0|1> <enter text>` to the FIFO named by ROSIE_KEYBOARD
    once the screen with the keyboard's room on it is drawn, and `hide` to take it back;
  * from `show` to `hide`, send nothing to the panel in the 400 rows from `top` down and
    ignore touches there;
  * take the keys from Rosie's input node: EV_MSC, code 0x40, the value being the
    character; 8 Backspace, 13 Enter, 2 Left, 6 Right, 27 "put the keyboard away".

KOReader's keyboard is a widget, ui/widget/virtualkeyboard, that its text fields create,
show and ask for its height. The widget handed out here is that class with its keys left
out: it builds an empty band of Rosie's height where upstream builds keys, tells Rosie
when it is shown and closed, and what Rosie types goes through the same methods the keys
of KOReader's keyboard call (addChar, delChar, leftChar, rightChar). Everything else about
text entry stays KOReader's. KOReader's own keyboard is never drawn: there is one
keyboard on eros, and it is Rosie's.

  * Rosie draws its keyboard upright, in the bottom rows of the upright screen. A text
    field opened while the screen is turned turns it upright for as long as the keyboard
    is up, and back afterwards; its dialog is built again for the upright screen.
  * Where Rosie's keyboard is not to be had (no ROSIE_KEYBOARD, nobody reading it: a
    Rosie before 0.2.6, the simulator without -K) the band stays empty and nothing can
    be typed on the screen. That is said once in the log.
--]]

local bit = require("bit")
local ffi = require("ffi")
local logger = require("logger")
local C = ffi.C

require("ffi/posix_h")

local NAME = "ui/widget/virtualkeyboard"
-- rosie_ui::widget::KEYBOARD_H
local KEYBOARD_H = 400

local SoftKeyboard = {}

local fd = -1
-- The keyboard widget Rosie's keys go to: the one shown last.
local active

local function send(line)
    if fd < 0 then return end
    if C.write(fd, line, #line) ~= #line then
        logger.warn("eros: Rosie did not take the keyboard request", (line:gsub("\n", "")))
    end
end

local function utf8char(code)
    if code < 0x80 then
        return string.char(code)
    elseif code < 0x800 then
        return string.char(0xC0 + bit.rshift(code, 6), 0x80 + bit.band(code, 0x3F))
    elseif code < 0x10000 then
        return string.char(0xE0 + bit.rshift(code, 12), 0x80 + bit.band(bit.rshift(code, 6), 0x3F),
            0x80 + bit.band(code, 0x3F))
    end
    return string.char(0xF0 + bit.rshift(code, 18), 0x80 + bit.band(bit.rshift(code, 12), 0x3F),
        0x80 + bit.band(bit.rshift(code, 6), 0x3F), 0x80 + bit.band(code, 0x3F))
end

-- One key from Rosie, by its character code.
local function typed(code)
    local kb = active
    if not kb or not kb.inputbox then return end
    if code == 8 then
        kb:delChar()
    elseif code == 13 then
        kb:addChar("\n")
    elseif code == 2 then
        kb:leftChar()
    elseif code == 6 then
        kb:rightChar()
    elseif code == 27 then
        kb.inputbox:onCloseKeyboard()
    elseif code >= 32 and code ~= 127 and code <= 0x10FFFF then
        kb:addChar(utf8char(code))
    end
end

-- The class KOReader's text fields get: upstream's, with Rosie's keyboard for a picture.
local function wrap(Real)
    local BottomContainer = require("ui/widget/container/bottomcontainer")
    local Blitbuffer = require("ffi/blitbuffer")
    local Device = require("device")
    local FrameContainer = require("ui/widget/container/framecontainer")
    local Geom = require("ui/geometry")
    local GestureRange = require("ui/gesturerange")
    local UIManager = require("ui/uimanager")
    local Widget = require("ui/widget/widget")
    local Screen = Device.screen

    local Event = require("ui/event")
    local Keyboard = Real:extend{}

    -- The rotation the screen had before a keyboard turned it upright, while one is up.
    local turned_from
    -- The screen was turned upright under a dialog that is being built.
    local relayout = false

    function Keyboard:init()
        -- Before anything is measured: Rosie's keyboard is upright, so the screen is.
        if Screen:getRotationMode() ~= Screen.DEVICE_ROTATED_UPRIGHT then
            if turned_from == nil then turned_from = Screen:getRotationMode() end
            UIManager:broadcastEvent(Event:new("SetRotationMode", Screen.DEVICE_ROTATED_UPRIGHT))
            -- The dialog this keyboard belongs to measured the screen before the turn. (Not
            -- kept on the keyboard: a dialog makes more than one while it measures itself.)
            relayout = true
        end
        Real.init(self)
        -- Touches in the band are Rosie's: taken here so nothing underneath answers them.
        local range = Geom:new{ x = 0, y = Screen:getHeight() - KEYBOARD_H, w = Screen:getWidth(), h = KEYBOARD_H }
        self.ges_events = {}
        for _, ges in ipairs({ "tap", "double_tap", "hold", "hold_pan", "hold_release", "swipe", "pan", "pan_release" }) do
            self.ges_events["Band_" .. ges] = { GestureRange:new{ ges = ges, range = range } }
            self["onBand_" .. ges] = function() return true end
        end
    end

    -- Where upstream builds its keys: an empty band, for Rosie to draw in.
    function Keyboard:addKeys()
        self.height = KEYBOARD_H
        local band = FrameContainer:new{
            margin = 0,
            bordersize = 0,
            padding = 0,
            background = Blitbuffer.COLOR_WHITE,
            Widget:new{ dimen = Geom:new{ w = self.width, h = self.height } },
        }
        self[1] = BottomContainer:new{
            dimen = Screen:getSize(),
            band,
        }
        self.dimen = Geom:new{ x = 0, y = Screen:getHeight() - self.height, w = self.width, h = self.height }
        band.dimen = self.dimen
    end

    function Keyboard:onShow()
        local r = Real.onShow(self)
        active = self
        -- Rosie is asked once the screen with the empty band is on the panel.
        UIManager:nextTick(function()
            if active ~= self or not self.visible then return end
            if relayout then
                -- Laid out for the turned screen: have the dialog build itself again,
                -- which makes a new keyboard, and that one asks Rosie.
                relayout = false
                local dialog = self.inputbox and self.inputbox.parent
                if dialog and dialog.reinit then
                    dialog:reinit()
                    UIManager:setDirty("all", "full")
                    return
                end
            end
            UIManager:forceRePaint()
            Screen.eros_keyboard_top = Screen:getHeight() - KEYBOARD_H
            send(string.format("show %d 1 \n", Screen.eros_keyboard_top))
        end)
        return r
    end

    function Keyboard:onCloseWidget()
        if active == self then
            active = nil
            if Screen.eros_keyboard_top then
                Screen.eros_keyboard_top = nil
                send("hide\n")
            end
            -- Back to how the screen was turned, unless another keyboard came up meanwhile.
            if turned_from ~= nil then
                UIManager:nextTick(function()
                    if active == nil and turned_from ~= nil then
                        local mode = turned_from
                        turned_from = nil
                        UIManager:broadcastEvent(Event:new("SetRotationMode", mode))
                    end
                end)
            end
        end
        return Real.onCloseWidget(self)
    end

    -- There are no layers to show: Shift and the symbol pages are Rosie's.
    function Keyboard:setLayer() end

    return Keyboard
end

--- Makes KOReader's text fields use Rosie's keyboard. `backend` is device/eros/input.
function SoftKeyboard.install(backend)
    local path = os.getenv("ROSIE_KEYBOARD")
    if path and path ~= "" then
        -- Fails when nobody reads it; never blocks on a Rosie that stopped reading.
        fd = C.open(path, bit.bor(C.O_WRONLY, C.O_APPEND, C.O_NONBLOCK, C.O_CLOEXEC))
    end
    if fd < 0 then
        logger.warn("eros: Rosie's keyboard cannot be asked for (ROSIE_KEYBOARD: " .. tostring(path)
            .. "): there is no on-screen keyboard")
    end

    backend.soft_key_handler = function(code)
        local UIManager = require("ui/uimanager")
        UIManager:nextTick(function()
            local ok, err = pcall(typed, code)
            if not ok then logger.warn("eros: key from Rosie's keyboard:", err) end
        end)
    end

    -- The class is made when KOReader first asks for the module: upstream's file is
    -- found the way `require` would find it, then wrapped.
    package.preload[NAME] = function()
        package.preload[NAME] = nil
        local Real
        for _, searcher in ipairs(package.loaders) do
            local loader = searcher(NAME)
            if type(loader) == "function" then
                Real = loader(NAME)
                break
            end
        end
        assert(type(Real) == "table", "upstream's keyboard widget was not found")
        return wrap(Real)
    end
end

return SoftKeyboard
