// Part of the eros build of Chromium (tahuffman1s/rosie-apps, apps/chromium).
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

#ifndef COMPONENTS_VIZ_SERVICE_DISPLAY_EMBEDDER_SOFTWARE_OUTPUT_DEVICE_EROS_H_
#define COMPONENTS_VIZ_SERVICE_DISPLAY_EMBEDDER_SOFTWARE_OUTPUT_DEVICE_EROS_H_

#include <memory>

#include "components/viz/service/display/software_output_device.h"

namespace viz {

// The compositor's output for eros: the page as 8-bit grey in a file that is
// mapped by the app that draws it on the panel (--eros-screen=<file>), at the
// pace of an e-ink panel (--eros-frame-ms=<ms>).
//
// Returns nullptr without --eros-screen, or if the file cannot be used: then
// headless goes on as upstream made it.
std::unique_ptr<SoftwareOutputDevice> CreateSoftwareOutputDeviceEros();

}  // namespace viz

#endif  // COMPONENTS_VIZ_SERVICE_DISPLAY_EMBEDDER_SOFTWARE_OUTPUT_DEVICE_EROS_H_
