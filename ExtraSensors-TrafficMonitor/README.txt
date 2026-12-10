ExtraSensors - TrafficMonitor plugin (API v7 behaviour, built against v8 header)

Items (each can be enabled separately in TrafficMonitor display settings,
main window and taskbar):
  CPU Power                       W
  GPU Power                       W
  GPU VRAM Usage (%)              %   (has taskbar usage graph)
  GPU VRAM Usage (Used/Total)     GB  (has taskbar usage graph)
  RAM Temperature                 C   (has taskbar usage graph)

Sensor selection (LibreHardwareMonitor)
  CPU Power    first CPU, Power sensor "CPU Package" (Intel) or "Package" (AMD)
  GPU          NVIDIA first, else AMD, else Intel
  GPU Power    Power sensor "GPU Package", then "GPU Power", then first Power sensor
  VRAM         "GPU Memory Used/Total" (or Free), else "D3D Dedicated Memory ..."
               percentage is computed as used / total
  RAM Temp     hottest Temperature sensor under any Memory hardware
A missing sensor shows "--". Hover tooltip lists all items and any backend error.

Build
  Visual Studio 2022: "Desktop development with C++", "C++/CLI support for v143",
  ".NET Framework 4.7.2 targeting pack".
  Open ExtraSensors.vcxproj, choose Release, platform must match TrafficMonitor
  (x64 TrafficMonitor -> x64 plugin).
  Command line (Developer prompt):
    msbuild ExtraSensors.vcxproj /p:Configuration=Release /p:Platform=x64

Install
  Copy bin\x64\Release\ExtraSensors.dll and LibreHardwareMonitorLib.dll into
  TrafficMonitor\plugins\ and restart TrafficMonitor.
  Run TrafficMonitor as administrator, otherwise CPU power is unavailable.

Conflicts
  Both this plugin and the stock HardwareMonitor plugin use the same
  LibreHardwareMonitorLib.dll. Do not run both at once.

RAM temperature
  The LibreHardwareMonitorLib.dll bundled here (0.9.4) has no DIMM temperature
  code. Replace it with a newer net472 build that reports DIMM temperature on
  your hardware, then rebuild. Check first with the standalone LibreHardwareMonitor
  app of that version: if a Temperature sensor appears under "Memory", this plugin
  will show it.

Tests (native logic only, no Windows needed)
  cd tests
  g++ -std=c++14 -Wall -Wextra -D'__declspec(x)=' -I.. ../ExtraItem.cpp ../ExtraSensors.cpp stub_backend.cpp test_main.cpp -o t
  ./t
