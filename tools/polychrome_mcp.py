import json
import os
from typing import Literal

import win32con
import win32file
import win32pipe
from mcp.server.fastmcp import FastMCP

mcp = FastMCP("Polychrome")
pipe = r"\\.\pipe\Polychrome.Lighting" + (".Demo" if "POLYCHROME_DEMO" in os.environ else "")
Color = tuple[int, int, int]


def request(tool, **fields):
    data = json.dumps(dict(tool=tool, **fields)).encode() + b"\n"
    if len(data) > 8192:
        raise ValueError("Request exceeds 8 KiB")
    try:
        win32pipe.WaitNamedPipe(pipe, 1500)
        handle = win32file.CreateFile(pipe, win32con.GENERIC_READ | win32con.GENERIC_WRITE,
                                      0, None, win32con.OPEN_EXISTING, win32con.SECURITY_SQOS_PRESENT, None)
    except win32file.error as exc:
        raise RuntimeError("Open Polychrome with agent access enabled and retry") from exc
    try:
        win32file.WriteFile(handle, data)
        reply = bytearray()
        while not reply.endswith(b"\n"):
            reply.extend(win32file.ReadFile(handle, 65536)[1])
            if len(reply) > 2**20:
                raise ValueError("Response exceeds 1 MiB")
    finally:
        handle.Close()
    result = json.loads(reply)
    if "error" in result:
        raise ValueError(result["error"])
    return result


@mcp.tool()
def status() -> dict:
    """List live devices, effects, sensors and screens."""
    return request("status")


@mcp.tool()
def set_lighting(device: str, effect: Literal["static", "breathing", "temperature", "spectrum", "off"],
                 color: Color | None = None, speed: float = 1, brightness: int | None = None) -> dict:
    """Set a device's base effect. RGB 0-255, speed 0.1-4, brightness 0-100%. Zones remain."""
    return request("lighting", device=device, effect=effect, color=color, speed=speed,
                   brightness=brightness)


@mcp.tool()
def set_display(screen: str, readings: list[str] | None = None, brightness: int | None = None) -> dict:
    """Update an enabled LCD. Choose up to four sensor IDs ([] for defaults) and/or brightness 0-100%."""
    return request("display", screen=screen, readings=readings, brightness=brightness)


if __name__ == "__main__":
    mcp.run(transport="stdio")
