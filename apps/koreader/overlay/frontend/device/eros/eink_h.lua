-- The eros e-ink driver's own calls, from driver/kernel/eros_eink_uapi.h in the eros
-- repository. Written by hand: EROS_IOC_UPDATE is _IOW('F', 0xe0, 32 bytes), EROS_IOC_WAIT
-- _IOW('F', 0xe1, 8 bytes), EROS_IOC_INFO _IOR('F', 0xe2, 152 bytes).

require("ffi").cdef[[
static const unsigned EROS_WF_INIT = 0;
static const unsigned EROS_WF_DU = 1;
static const unsigned EROS_WF_GC16 = 2;
static const unsigned EROS_WF_GL16 = 3;
static const unsigned EROS_WF_A2 = 6;
static const unsigned EROS_WF_DU4 = 7;
static const unsigned EROS_WF_FAST = 8;
static const unsigned EROS_UPD_FULL = 1;
static const unsigned EROS_UPD_AUTO_FAST = 2;
static const unsigned EROS_WAIT_ALL = 4294967295;
struct eros_update_req {
  uint32_t x;
  uint32_t y;
  uint32_t width;
  uint32_t height;
  uint32_t waveform;
  uint32_t flags;
  uint32_t marker;
  uint32_t reserved;
};
struct eros_wait {
  uint32_t marker;
  uint32_t timeout_ms;
};
struct eros_info {
  uint32_t width;
  uint32_t height;
  uint32_t frame_rate;
  int32_t temperature;
  uint32_t state;
  uint32_t faults;
  uint32_t frames[16];
  char waveform_name[64];
};
static const unsigned EROS_IOC_UPDATE = 1075857120;
static const unsigned EROS_IOC_WAIT = 1074284257;
static const unsigned EROS_IOC_INFO = 2157463266;
]]
