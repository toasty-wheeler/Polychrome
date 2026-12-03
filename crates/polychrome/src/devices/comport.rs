//! Minimal Win32 serial port, set up the way .NET's SerialPort does it
//! (binary, DTR and RTS enabled, no flow control). The `serialport` crate
//! received nothing from the HM Hub's CDC port, while this does.

use std::io;
use windows_sys::Win32::Devices::Communication::{
    EscapeCommFunction, GetCommState, SetCommState, SetCommTimeouts, SetupComm, COMMTIMEOUTS, DCB,
    SETDTR, SETRTS,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
};

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

pub struct Com(HANDLE);

unsafe impl Send for Com {}

impl Com {
    /// Open `COMn`; reads return 0 after `read_timeout_ms` with no data.
    pub fn open(name: &str, baud: u32, read_timeout_ms: u32) -> io::Result<Com> {
        let path: Vec<u16> = format!(r"\\.\{name}")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        unsafe {
            let h = CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let com = Com(h);
            SetupComm(h, 65536, 65536);
            let mut dcb: DCB = std::mem::zeroed();
            dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
            if GetCommState(h, &mut dcb) == 0 {
                return Err(io::Error::last_os_error());
            }
            dcb.BaudRate = baud;
            dcb.ByteSize = 8;
            dcb.Parity = 0; // none
            dcb.StopBits = 0; // one
                              // fBinary, fDtrControl = enable, fRtsControl = enable; everything
                              // else (flow control, abort on error, null stripping) off.
            dcb._bitfield = 1 | (1 << 4) | (1 << 12);
            if SetCommState(h, &dcb) == 0 {
                return Err(io::Error::last_os_error());
            }
            let t = COMMTIMEOUTS {
                ReadIntervalTimeout: u32::MAX,
                ReadTotalTimeoutMultiplier: u32::MAX,
                ReadTotalTimeoutConstant: read_timeout_ms.max(1),
                WriteTotalTimeoutMultiplier: 0,
                WriteTotalTimeoutConstant: 2000,
            };
            if SetCommTimeouts(h, &t) == 0 {
                return Err(io::Error::last_os_error());
            }
            EscapeCommFunction(h, SETDTR);
            EscapeCommFunction(h, SETRTS);
            Ok(com)
        }
    }

    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        let ok = unsafe {
            ReadFile(
                self.0,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(n as usize)
    }

    pub fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            let mut n = 0u32;
            let ok = unsafe {
                WriteFile(
                    self.0,
                    data.as_ptr(),
                    data.len() as u32,
                    &mut n,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "write timed out"));
            }
            data = &data[n as usize..];
        }
        Ok(())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// COM port names present right now (from the SERIALCOMM device map).
pub fn present() -> Vec<String> {
    let Ok(k) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"HARDWARE\DEVICEMAP\SERIALCOMM")
    else {
        return Vec::new();
    };
    k.enum_values()
        .flatten()
        .filter_map(|(n, _)| k.get_value::<String, _>(&n).ok())
        .collect()
}
