# Sensor helper libraries

`sensors\PolychromeSensors.exe` (built from `sensor-host\`) reads temperatures
and fans and sets fan controls through these unmodified NuGet packages:

| Package | Version | License |
|---|---|---|
| LibreHardwareMonitorLib | 0.9.6 | MPL-2.0 |
| BlackSharp.Core | 1.0.4 | MPL-2.0 |
| DiskInfoToolkit | 1.1.2 | MPL-2.0 |
| RAMSPDToolkit-NDD | 1.4.2 | MPL-2.0 |
| HidSharp | 2.6.4 | Apache-2.0 (see HidSharp-LICENSE.txt) |

MPL-2.0 text: https://mozilla.org/MPL/2.0/ . Source code for the MPL-2.0
packages: https://github.com/LibreHardwareMonitor/LibreHardwareMonitor and the
projects linked from each package's NuGet page. Polychrome does not modify
them; they run in their own process and are loaded as ordinary libraries.

Motherboard sensors use the PawnIO driver (https://pawnio.eu); its installer
ships in Polychrome's `pawnio` folder (see the README there).
