ExtraSensors - build commands (Windows, PowerShell)

1. One-time prerequisites (administrator PowerShell)
```
& "C:\Program Files (x86)\Microsoft Visual Studio\Installer\vs_installer.exe" modify --installPath "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools" --add Microsoft.VisualStudio.Component.VC.CLI.Support --add Microsoft.Net.Component.4.7.2.TargetingPack --passive
```
2. Verify the .NET 4.7.2 targeting pack (v4.7.2 must be listed)
```
dir "C:\Program Files (x86)\Reference Assemblies\Microsoft\Framework\.NETFramework"
```
3. Build (Developer PowerShell for VS, inside the ExtraSensors folder)

64-bit TrafficMonitor:
```
msbuild ExtraSensors.vcxproj /p:Configuration=Release /p:Platform=x64 /p:PlatformToolset=v145
```
32-bit TrafficMonitor:
```
msbuild ExtraSensors.vcxproj /p:Configuration=Release /p:Platform=Win32 /p:PlatformToolset=v145
```
Visual Studio 2022: use /p:PlatformToolset=v143 instead of v145.

4. Copy to TrafficMonitor (quit TrafficMonitor first; replace the path)
```
Copy-Item .\bin\x64\Release\ExtraSensors.dll, .\bin\x64\Release\LibreHardwareMonitorLib.dll -Destination "C:\path\to\TrafficMonitor\plugins" -Force
```
For a Win32 build, use .\bin\Win32\Release\ in the command above.

5. Start TrafficMonitor as administrator, then check:
Right-click > Other Functions > Plugin Management
Right-click > Display Items (tick the Extra Sensors items)
