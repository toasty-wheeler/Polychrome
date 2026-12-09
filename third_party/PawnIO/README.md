# PawnIO driver installer

`pawnio\PawnIO_setup.exe` is PawnIO's official, signed installer, version 2.2.0,
unmodified:
https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe
(SHA-256 1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032,
signed by namazso.eu).

PawnIO is a small signed kernel driver that the bundled OpenRGB (RAM and
other SMBus devices) and the sensor helper (motherboard fans, CPU
temperatures) use to reach the hardware. Polychrome runs this installer with
`-install -silent` when you click **Set up RAM access** or **Set up full
sensor access** and the driver is missing. To remove the driver, use
"PawnIO" in Windows' installed apps list.

PawnIO is licensed under the GNU General Public License, version 2 (see
COPYING). Source code: https://github.com/namazso/PawnIO
Website: https://pawnio.eu
