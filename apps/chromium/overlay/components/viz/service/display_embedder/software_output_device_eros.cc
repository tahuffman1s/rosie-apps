// Part of the eros build of Chromium (tahuffman1s/rosie-apps, apps/chromium).
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

#include "components/viz/service/display_embedder/software_output_device_eros.h"

#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <string>
#include <utility>

#include "base/command_line.h"
#include "base/compiler_specific.h"
#include "base/files/file_path.h"
#include "base/files/scoped_file.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/posix/eintr_wrapper.h"
#include "base/strings/string_number_conversions.h"
#include "base/time/time.h"
#include "third_party/skia/include/core/SkPixmap.h"
#include "third_party/skia/include/core/SkSurface.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/vsync_provider.h"

namespace viz {
namespace {

constexpr char kErosScreen[] = "eros-screen";
constexpr char kErosFrameMs[] = "eros-frame-ms";

// The head of the file; the app's side is apps/chromium/src/screen.rs. The app
// makes the file, as large as the largest page it will ask for.
struct Head {
  uint32_t magic;
  uint32_t version;
  // The page, in pixels. Its rows follow each other without a gap.
  uint32_t width;
  uint32_t height;
  // Odd while pixels are being written, and larger by two with every picture.
  std::atomic<uint32_t> seq;
  uint32_t unused[11];
};
static_assert(sizeof(Head) == 64);
static_assert(std::atomic<uint32_t>::is_always_lock_free);

constexpr uint32_t kMagic = 0x534f5245;  // "EROS"
constexpr uint32_t kVersion = 1;

// One row of 32-bit pixels to grey (BT.601). Plain enough for the compiler to
// make NEON of it.
UNSAFE_BUFFER_USAGE void GreyRow(const uint8_t* __restrict in,
                                 uint8_t* __restrict out,
                                 int n) {
  constexpr int r = SK_R32_SHIFT / 8;
  constexpr int g = SK_G32_SHIFT / 8;
  constexpr int b = SK_B32_SHIFT / 8;
  for (int i = 0; i < n; ++i) {
    UNSAFE_BUFFERS(out[i] = static_cast<uint8_t>(
                       (in[4 * i + r] * 77 + in[4 * i + g] * 150 +
                        in[4 * i + b] * 29 + 128) >>
                       8));
  }
}

class SoftwareOutputDeviceEros : public SoftwareOutputDevice {
 public:
  SoftwareOutputDeviceEros(void* map, size_t size, base::TimeDelta interval)
      : head_(static_cast<Head*>(map)), size_(size) {
    // The panel needs a quarter of a second to show a change. Every frame
    // drawn in between is work nobody sees, so the page's clock (animations,
    // requestAnimationFrame, scrolling) runs at this pace too.
    vsync_provider_ = std::make_unique<gfx::FixedVSyncProvider>(
        base::TimeTicks::Now(), interval);
  }
  ~SoftwareOutputDeviceEros() override { munmap(head_.get(), size_); }

  void Resize(const gfx::Size& size, float scale) override {
    all_ |= size != viewport_pixel_size_;
    SoftwareOutputDevice::Resize(size, scale);
  }

  void EndPaint() override {
    SkPixmap from;
    if (!surface_ || !surface_->peekPixels(&from)) {
      return;
    }
    const size_t width = from.width();
    const size_t height = from.height();
    if (sizeof(Head) + width * height > size_) {
      LOG(ERROR) << "eros: a page of " << width << "x" << height
                 << " does not fit the screen file";
      return;
    }
    gfx::Rect area(from.width(), from.height());
    if (!all_) {
      area.Intersect(damage_rect_);
    }
    all_ = false;
    if (area.IsEmpty()) {
      return;
    }

    const uint32_t seq = head_->seq.load(std::memory_order_relaxed) & ~1u;
    head_->seq.store(seq + 1, std::memory_order_relaxed);
    std::atomic_thread_fence(std::memory_order_release);
    head_->width = width;
    head_->height = height;
    UNSAFE_BUFFERS({
      uint8_t* const pixels = reinterpret_cast<uint8_t*>(head_.get() + 1);
      for (int y = area.y(); y < area.bottom(); ++y) {
        GreyRow(reinterpret_cast<const uint8_t*>(from.addr32(area.x(), y)),
                pixels + y * width + area.x(), area.width());
      }
    });
    head_->seq.store(seq + 2, std::memory_order_release);
  }

 private:
  const raw_ptr<Head> head_;
  const size_t size_;
  bool all_ = true;
};

}  // namespace

std::unique_ptr<SoftwareOutputDevice> CreateSoftwareOutputDeviceEros() {
  const base::CommandLine& cmd = *base::CommandLine::ForCurrentProcess();
  const base::FilePath path = cmd.GetSwitchValuePath(kErosScreen);
  if (path.empty()) {
    return nullptr;
  }
  base::ScopedFD fd(
      HANDLE_EINTR(open(path.value().c_str(), O_RDWR | O_CLOEXEC)));
  struct stat st;
  if (!fd.is_valid() || fstat(fd.get(), &st) != 0 ||
      st.st_size <= static_cast<off_t>(sizeof(Head))) {
    PLOG(ERROR) << "eros: cannot use " << path;
    return nullptr;
  }
  const size_t size = st.st_size;
  void* map =
      mmap(nullptr, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd.get(), 0);
  if (map == MAP_FAILED) {
    PLOG(ERROR) << "eros: cannot map " << path;
    return nullptr;
  }
  const Head* head = static_cast<const Head*>(map);
  if (head->magic != kMagic || head->version != kVersion) {
    LOG(ERROR) << "eros: " << path << " is not a screen of version "
               << kVersion;
    munmap(map, size);
    return nullptr;
  }
  int ms = 0;
  if (!base::StringToInt(cmd.GetSwitchValueASCII(kErosFrameMs), &ms)) {
    ms = 100;
  }
  return std::make_unique<SoftwareOutputDeviceEros>(
      map, size, base::Milliseconds(std::clamp(ms, 16, 1000)));
}

}  // namespace viz
