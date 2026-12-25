--[[
Input on eros: a reader for Linux event devices (/dev/input/event*), written with the
FFI, with what Rosie expects of an app built in.

It offers the part of libkoreader-input.so's interface that frontend/device/input.lua
uses (that file takes a backend it is given):

    input.open(path)             -> fd      (raises an error if it cannot be opened)
    input.fdopen(fd)
    input.close(fd)              -> true | nil, errno
    input.closeAll()
    input.waitForEvent(sec, usec) -> true, { event, ... }   something was read
                                     false, C.ETIME          nothing within the time
                                     false, errno            call again (EINTR) or poll failed

An event is { type, code, value, time = { sec, usec } }, as in <linux/input.h>. No
timers of its own: frontend/device/input.lua then times gestures with poll time-outs.

Why not libkoreader-input.so: these things have to happen below KOReader's gesture code.

  * The top 40 rows are Rosie's. A tap there, or a swipe down that begins there, opens
    Rosie's quick settings over the app (docs/apps.md in the rosie repository). A touch
    that begins there is not passed on, so KOReader does not also answer it.
  * Rosie's own input node (a FIFO among the event devices: its mouse as touches, the
    keys of a USB keyboard as the device's keys) is opened like a device, and the keys of
    Rosie's on-screen keyboard that arrive on it (EV_MSC, code 0x40) go to
    input.soft_key_handler instead of to KOReader's event code.
  * SIGTERM (Rosie asks the app to leave) is read here as a file descriptor and goes to
    input.term_handler, so KOReader can save and close instead of being killed.
  * A multi-touch screen's single-touch companion events (ABS_X, ABS_Y, BTN_TOUCH,
    which the kernel adds for old programs) are dropped: KOReader's touch code would
    take ABS_X for the position of the current slot.
--]]

local bit = require("bit")
local ffi = require("ffi")
local C = ffi.C

require("ffi/posix_h")
require("ffi/linux_input_h")

local band, bor, rshift = bit.band, bit.bor, bit.rshift

-- <linux/input.h>: EVIOCSCLOCKID = _IOW('E', 0xa0, int), and
-- EVIOCGBIT(EV_ABS, 8) = _IOR('E', 0x20 + EV_ABS, char[8]).
ffi.cdef[[
static const unsigned EROS_EVIOCSCLOCKID = 1074021792;
static const unsigned EROS_EVIOCGBIT_ABS_8 = 2148025635;
int eros_signalfd(int fd, const void *mask, int flags) __asm__("signalfd");
int eros_sigprocmask(int how, const void *set, void *old) __asm__("sigprocmask");
int eros_sigemptyset(void *set) __asm__("sigemptyset");
int eros_sigaddset(void *set, int sig) __asm__("sigaddset");
]]

-- POLLERR | POLLHUP | POLLNVAL (the last is not in ffi/posix_h.lua)
local POLL_GONE = 8 + 16 + 32
local S_IFMT, S_IFIFO = 0xF000, 0x1000
local SIGTERM, SIG_BLOCK = 15, 0
local EV_MSC, MSC_SOFT_KEY = 4, 0x40

local MAX_FDS = 24
local BATCH = 64

local input = {
    -- Rows at the top that are Rosie's (0: none).
    top_rows = 40,
    -- function(character code): a key of Rosie's on-screen keyboard.
    soft_key_handler = nil,
    -- function(): Rosie asked the app to leave.
    term_handler = nil,
}

local poll_fds = ffi.new("struct pollfd[?]", MAX_FDS)
local nfds = 0
-- [fd] = { mt = multi-touch screen, slot = the device's current slot, out_slot = the
--          slot KOReader was last told, dropped = { [slot] = true },
--          frame = events since the last SYN_REPORT }
local dev = {}
local term_fd = -1

local ev_buf = ffi.new("struct input_event[?]", BATCH)
local ev_size = ffi.sizeof("struct input_event")
local buf_size = ev_size * BATCH

local function add(fd)
    assert(nfds < MAX_FDS, "too many input devices")
    poll_fds[nfds].fd = fd
    poll_fds[nfds].events = C.POLLIN
    poll_fds[nfds].revents = 0
    nfds = nfds + 1

    local d = { mt = false, slot = 0, out_slot = 0, dropped = {}, frame = {} }
    dev[fd] = d

    local clock = ffi.new("int[1]", C.CLOCK_MONOTONIC)
    C.ioctl(fd, C.EROS_EVIOCSCLOCKID, clock)

    local abs_bits = ffi.new("uint8_t[8]")
    if C.ioctl(fd, C.EROS_EVIOCGBIT_ABS_8, abs_bits) >= 0 then
        local code = C.ABS_MT_POSITION_X
        if band(abs_bits[rshift(code, 3)], bit.lshift(1, band(code, 7))) ~= 0 then
            d.mt = true
        end
    end
end

local function remove(fd)
    for i = 0, nfds - 1 do
        if poll_fds[i].fd == fd then
            for j = i, nfds - 2 do
                poll_fds[j].fd = poll_fds[j + 1].fd
                poll_fds[j].events = poll_fds[j + 1].events
            end
            nfds = nfds - 1
            dev[fd] = nil
            return true
        end
    end
    return false
end

local function is_fifo(path)
    local lfs = require("libs/libkoreader-lfs")
    return lfs.attributes(path, "mode") == "named pipe"
end

function input.open(path)
    -- A FIFO (Rosie's node) is opened for writing too: it then never reads as "hung
    -- up" while Rosie has it closed, which poll would report without end.
    local how = is_fifo(path) and C.O_RDWR or C.O_RDONLY
    local fd = C.open(path, bor(how, C.O_NONBLOCK, C.O_CLOEXEC))
    if fd < 0 then
        error("cannot open input device " .. tostring(path) .. ": " .. ffi.string(C.strerror(ffi.errno())))
    end
    add(fd)
    return fd
end

function input.fdopen(fd)
    add(fd)
    return fd
end

function input.close(fd)
    if not remove(fd) then
        return nil, C.ENODEV
    end
    C.close(fd)
    return true
end

function input.closeAll()
    for i = 0, nfds - 1 do
        C.close(poll_fds[i].fd)
    end
    nfds = 0
    dev = {}
    term_fd = -1
end

--- True if the device behind fd reports multi-touch positions.
function input.isMultiTouch(fd)
    return dev[fd] ~= nil and dev[fd].mt
end

--- From now on SIGTERM is read here and given to input.term_handler.
function input.watchTerm()
    if term_fd >= 0 then return true end
    -- Room for any C library's sigset_t.
    local set = ffi.new("uint8_t[256]")
    C.eros_sigemptyset(set)
    C.eros_sigaddset(set, SIGTERM)
    if C.eros_sigprocmask(SIG_BLOCK, set, nil) ~= 0 then return false end
    local fd = C.eros_signalfd(-1, set, bor(C.O_NONBLOCK, C.O_CLOEXEC))
    if fd < 0 then return false end
    term_fd = fd
    assert(nfds < MAX_FDS, "too many input devices")
    poll_fds[nfds].fd = fd
    poll_fds[nfds].events = C.POLLIN
    poll_fds[nfds].revents = 0
    nfds = nfds + 1
    return true
end

--- Throws away what is waiting to be read (after a sleep: the key that woke us).
function input.drain()
    for i = 0, nfds - 1 do
        local fd = poll_fds[i].fd
        if fd ~= term_fd then
            while tonumber(C.read(fd, ev_buf, buf_size)) >= ev_size do end
            if dev[fd] then dev[fd].frame = {} end
        end
    end
end

-- A handler has run and has most likely scheduled work in KOReader's main loop. That
-- loop looks at its schedule only when this backend hands it an event, so it is handed
-- one that means nothing: a key that has no name going up.
local function wake(events, count, time)
    count = count + 1
    events[count] = { type = C.EV_KEY, code = 0, value = 0, time = time }
    return count
end

-- One finished frame (everything up to and including a SYN_REPORT) of a device: leaves
-- out the slots whose touch began in Rosie's rows, appends the rest to `events`.
local function pass_frame(d, frame, events, count)
    local top = input.top_rows
    if top > 0 then
        -- Which slots begin a touch in this frame, and where.
        local slot = d.slot
        local begins, y = {}, {}
        for _, ev in ipairs(frame) do
            if ev.type == C.EV_ABS then
                if ev.code == C.ABS_MT_SLOT then
                    slot = ev.value
                elseif ev.code == C.ABS_MT_TRACKING_ID and ev.value >= 0 then
                    begins[slot] = true
                elseif ev.code == C.ABS_MT_POSITION_Y then
                    y[slot] = ev.value
                end
            end
        end
        for s in pairs(begins) do
            d.dropped[s] = y[s] ~= nil and y[s] < top or nil
        end
    end

    local slot = d.slot
    local kept = 0
    local ends = {}
    for _, ev in ipairs(frame) do
        local pass = true
        if ev.type == C.EV_ABS and ev.code >= C.ABS_MT_SLOT then
            if ev.code == C.ABS_MT_SLOT then
                -- Not passed on as it is: KOReader is told the slot when something
                -- for that slot is (below), so a slot left out leaves no trace.
                slot = ev.value
                pass = false
            elseif d.dropped[slot] then
                pass = false
                if ev.code == C.ABS_MT_TRACKING_ID and ev.value < 0 then
                    ends[slot] = true
                end
            elseif slot ~= d.out_slot then
                count = count + 1
                events[count] = { type = C.EV_ABS, code = C.ABS_MT_SLOT, value = slot, time = ev.time }
                d.out_slot = slot
            end
        elseif ev.type == EV_MSC and ev.code == MSC_SOFT_KEY then
            pass = false
            if input.soft_key_handler then
                input.soft_key_handler(ev.value)
                count = wake(events, count, ev.time)
                kept = kept + 1
            end
        end
        if pass then
            count = count + 1
            events[count] = ev
            if ev.type ~= C.EV_SYN then
                kept = kept + 1
            end
        end
    end
    d.slot = slot
    for s in pairs(ends) do
        d.dropped[s] = nil
    end
    return count, kept
end

function input.waitForEvent(sec, usec)
    local timeout = -1
    if sec then
        -- Round up: a time-out that ends early makes the caller spin.
        timeout = math.ceil(sec * 1000 + (usec or 0) / 1000)
    end

    local n = C.poll(poll_fds, nfds, timeout)
    if n < 0 then
        return false, ffi.errno()
    elseif n == 0 then
        return false, C.ETIME
    end

    local events = {}
    local count = 0
    local kept = 0
    local gone
    for i = 0, nfds - 1 do
        local revents = poll_fds[i].revents
        local fd = poll_fds[i].fd
        if revents ~= 0 and fd == term_fd then
            local info = ffi.new("uint8_t[128]")
            while tonumber(C.read(fd, info, 128)) > 0 do end
            if input.term_handler then
                input.term_handler()
                local ts = ffi.new("struct timespec")
                C.clock_gettime(C.CLOCK_MONOTONIC, ts)
                count = wake(events, count, { sec = tonumber(ts.tv_sec), usec = math.floor(tonumber(ts.tv_nsec) / 1000) })
                kept = kept + 1
            end
        elseif revents ~= 0 then
            local d = dev[fd]
            local got_any = false
            while true do
                local len = tonumber(C.read(fd, ev_buf, buf_size))
                if len < ev_size then break end
                got_any = true
                for k = 0, math.floor(len / ev_size) - 1 do
                    local ev = ev_buf[k]
                    local etype, code = ev.type, ev.code
                    local drop = d.mt and ((etype == C.EV_ABS and code < C.ABS_MT_SLOT)
                        or (etype == C.EV_KEY and code == C.BTN_TOUCH))
                    if not drop then
                        d.frame[#d.frame + 1] = {
                            type = etype,
                            code = code,
                            value = ev.value,
                            time = { sec = tonumber(ev.time.tv_sec), usec = tonumber(ev.time.tv_usec) },
                        }
                        if etype == C.EV_SYN and code == C.SYN_REPORT then
                            local frame = d.frame
                            d.frame = {}
                            local before, k2 = count
                            count, k2 = pass_frame(d, frame, events, count)
                            if k2 == 0 then
                                -- Nothing of the frame is left: its SYN_REPORT goes too.
                                for j = count, before + 1, -1 do events[j] = nil end
                                count = before
                            end
                            kept = kept + k2
                        end
                    end
                end
                if len < buf_size then break end
            end
            -- Readable, nothing to read, and the device says it is gone or broken.
            if not got_any and band(revents, POLL_GONE) ~= 0 then
                gone = gone or {}
                gone[#gone + 1] = fd
            end
        end
    end
    if gone then
        for _, fd in ipairs(gone) do
            remove(fd)
            C.close(fd)
        end
    end

    if kept > 0 then
        return true, events
    end
    -- Only events that were not passed on, or a device that went away. The time asked
    -- for has not passed, so this is not a time-out: EINTR makes the caller work out
    -- how long is left and call again.
    return false, C.EINTR
end

return input
