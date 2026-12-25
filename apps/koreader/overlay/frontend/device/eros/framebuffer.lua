--[[
The screen of eros: /dev/fb0 of the eros e-ink driver (1200x825, 8-bit grey, 0 black to
255 white; docs/eink-driver.md and driver/kernel/eros_eink_uapi.h in the eros repository).

KOReader draws into the mapped framebuffer; what it then asks to be refreshed is sent
with the driver's own call, EROS_IOC_UPDATE. An update never waits for another one: the
driver starts idle pixels on the next panel frame and takes care of busy ones itself.

This file extends KOReader's framebuffer base class directly and uses none of its
mxcfb code, so it does not depend on how upstream arranges that from release to release.

The panel is wired 1200 wide and held with its 825 side up: the base class turns the
drawing a quarter turn (is_always_portrait).

What KOReader asks for, and what the panel is given (the choices are Rosie's, found on
the device: its partial page refresh is GC16 on changed pixels, GL16 leaves ghosts):

  full, flashui, flashpartial   GC16, every pixel of the area driven (it flashes)
  partial, ui                   GC16, changed pixels only
  fast, a2                      A2: two levels, for taps, highlights and the keyboard;
                                the driver cleans up after it

The first update after start is a flashing GC16 of the whole screen, whatever was asked
for: the panel shows Rosie's picture, not ours.

Off the device (apps/koreader/sim.sh) EROS_FB_DEV names an ordinary file of 1200x825
bytes. It is mapped the same way; the update call fails on it, which is noted once, and
each update is written as a line to the file named by EROS_FB_LOG.
--]]

local ffi = require("ffi")
local BB = require("ffi/blitbuffer")
local C = ffi.C

require("ffi/posix_h")
require("ffi/linux_fb_h")
require("device/eros/eink_h")

-- <errno.h>, Linux; not all of them are in ffi/posix_h.lua.
local EBUSY = 16

local PANEL_W, PANEL_H = 1200, 825

local framebuffer = {
    device_node = "/dev/fb0",
    fd = -1,
    data = nil,
    fb_size = 0,
    marker = 0,
    -- Longest we wait for the panel when something asks us to (ms).
    wait_timeout_ms = 5000,
    is_sim = false,
    _first_update = true,
    _req = nil,
    _wait = nil,
    _log = nil,
    -- First row of Rosie's keyboard while it is shown, in KOReader's upright coordinates.
    eros_keyboard_top = nil,
}

local function page_align(size)
    return bit.band(size + 4095, -4096)
end

function framebuffer:init()
    self.fd = C.open(self.device_node, bit.bor(C.O_RDWR, C.O_CLOEXEC))
    assert(self.fd ~= -1, "cannot open the screen " .. self.device_node .. ": " .. ffi.string(C.strerror(ffi.errno())))

    -- The driver's own word on its size; an ordinary file (the simulator) has none.
    local w, h, line = PANEL_W, PANEL_H, PANEL_W
    local finfo = ffi.new("struct fb_fix_screeninfo")
    local vinfo = ffi.new("struct fb_var_screeninfo")
    if C.ioctl(self.fd, C.FBIOGET_FSCREENINFO, finfo) == 0 and C.ioctl(self.fd, C.FBIOGET_VSCREENINFO, vinfo) == 0 then
        assert(vinfo.bits_per_pixel == 8, "the eros screen is 8 bits a pixel, this one is not")
        w, h, line = vinfo.xres, vinfo.yres, finfo.line_length
    else
        self.is_sim = true
        io.write("eros: ", self.device_node, " is not a framebuffer device: drawing into it as a file\n")
    end

    self.fb_size = line * h
    self.data = C.mmap(nil, page_align(self.fb_size), bit.bor(C.PROT_READ, C.PROT_WRITE), C.MAP_SHARED, self.fd, 0)
    assert(tonumber(ffi.cast("intptr_t", self.data)) ~= C.MAP_FAILED, "cannot map the screen")

    self.bb = BB.new(w, h, BB.TYPE_BB8, self.data, line, line)
    self.bb:fill(BB.COLOR_WHITE)

    self._req = ffi.new("struct eros_update_req")
    self._wait = ffi.new("struct eros_wait")
    local log = os.getenv("EROS_FB_LOG")
    if log and log ~= "" then
        self._log = io.open(log, "a")
    end

    framebuffer.parent.init(self)
end

function framebuffer:close()
    if self.bb ~= nil then
        self.bb:free()
        self.bb = nil
    end
    if self.data then
        C.munmap(self.data, page_align(self.fb_size))
        self.data = nil
    end
    if self.fd ~= -1 then
        C.close(self.fd)
        self.fd = -1
    end
    if self._log then
        self._log:close()
        self._log = nil
    end
end

function framebuffer:_next_marker()
    local marker = self.marker + 1
    if marker >= 0xFFFFFFFF then
        marker = 1
    end
    self.marker = marker
    return marker
end

local function wait_for(fb, marker)
    if fb.is_sim then return 0 end
    fb._wait.marker = marker
    fb._wait.timeout_ms = fb.wait_timeout_ms
    return C.ioctl(fb.fd, C.EROS_IOC_WAIT, fb._wait)
end

local function update(fb, waveform, full, x, y, w, h)
    local bb = fb.full_bb or fb.bb
    if fb._first_update then
        fb._first_update = false
        waveform, full = C.EROS_WF_GC16, true
        x, y, w, h = 0, 0, bb:getWidth(), bb:getHeight()
    end
    -- While Rosie's keyboard is up (device/eros/softkeyboard.lua) its rows are Rosie's:
    -- nothing of ours in them goes to the panel.
    local top = fb.eros_keyboard_top
    if top then
        if y >= top then return end
        if y + h > top then h = top - y end
    end
    -- From KOReader's turned coordinates to the panel's own.
    x, y, w, h = bb:getBoundedRect(x, y, w, h)
    x, y, w, h = bb:getPhysicalRect(x, y, w, h)
    if w < 1 or h < 1 then
        return
    end

    local req = fb._req
    req.x, req.y, req.width, req.height = x, y, w, h
    req.waveform = waveform
    req.flags = full and C.EROS_UPD_FULL or 0
    req.marker = fb:_next_marker()
    req.reserved = 0

    if fb._log then
        fb._log:write(string.format("update %d %d %d %d waveform %d flags %d marker %d\n",
            x, y, w, h, waveform, req.flags, req.marker))
        fb._log:flush()
    end
    if fb.is_sim then return end

    if C.ioctl(fb.fd, C.EROS_IOC_UPDATE, req) == -1 then
        local err = ffi.errno()
        if err == EBUSY then
            -- 64 updates in flight: let the panel catch up, then try once more.
            wait_for(fb, C.EROS_WAIT_ALL)
            if C.ioctl(fb.fd, C.EROS_IOC_UPDATE, req) == 0 then return end
            err = ffi.errno()
        end
        fb.debug("eros: EROS_IOC_UPDATE failed:", ffi.string(C.strerror(err)))
    end
end

function framebuffer:refreshFullImp(x, y, w, h)
    update(self, C.EROS_WF_GC16, true, x, y, w, h)
end
framebuffer.refreshFlashPartialImp = framebuffer.refreshFullImp
framebuffer.refreshFlashUIImp = framebuffer.refreshFullImp

function framebuffer:refreshPartialImp(x, y, w, h)
    update(self, C.EROS_WF_GC16, false, x, y, w, h)
end
framebuffer.refreshNoMergePartialImp = framebuffer.refreshPartialImp
framebuffer.refreshUIImp = framebuffer.refreshPartialImp
framebuffer.refreshNoMergeUIImp = framebuffer.refreshPartialImp

function framebuffer:refreshFastImp(x, y, w, h)
    update(self, C.EROS_WF_A2, false, x, y, w, h)
end
framebuffer.refreshA2Imp = framebuffer.refreshFastImp

function framebuffer:refreshWaitForLastImp()
    if self.marker ~= 0 then
        wait_for(self, self.marker)
    end
end

--- Waits until the panel shows everything that was sent (before the device sleeps).
function framebuffer:waitForAll()
    wait_for(self, C.EROS_WAIT_ALL)
end

--- The next update is a flashing one of the whole screen (after a sleep).
function framebuffer:forgetPanel()
    self._first_update = true
end

--- Size, temperature, state and fault count as the driver reports them, or nil.
function framebuffer:getErosInfo()
    if self.is_sim then return nil end
    local info = ffi.new("struct eros_info")
    if C.ioctl(self.fd, C.EROS_IOC_INFO, info) ~= 0 then return nil end
    return {
        width = info.width,
        height = info.height,
        frame_rate = info.frame_rate,
        temperature = info.temperature,
        state = info.state,
        faults = info.faults,
        waveform_name = ffi.string(info.waveform_name),
    }
end

return require("ffi/framebuffer"):extend(framebuffer)
