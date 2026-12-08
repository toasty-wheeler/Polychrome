//! Raw USB for screens that take frames on a bulk endpoint, through `nusb`
//! (WinUSB on Windows: the device, or the interface, needs the WinUSB driver;
//! most of these ship with it, the G19 needs Zadig once), and COM ports by
//! USB id.

use nusb::transfer::{Bulk, ControlOut, ControlType, In, Out, Recipient};
use nusb::{Endpoint, MaybeFuture};
use std::time::Duration;

pub fn list() -> Vec<nusb::DeviceInfo> {
    nusb::list_devices().wait().map(|i| i.collect()).unwrap_or_default()
}

/// An open bulk interface: one OUT endpoint and, optionally, one IN.
pub struct BulkLink {
    _device: nusb::Device,
    iface: nusb::Interface,
    out: Endpoint<Bulk, Out>,
    inp: Option<Endpoint<Bulk, In>>,
    /// Other interfaces claimed for `write_to` / `read_from`.
    more_ifaces: Vec<nusb::Interface>,
    more_out: Vec<(u8, Endpoint<Bulk, Out>)>,
    more_in: Vec<(u8, Endpoint<Bulk, In>)>,
}

impl BulkLink {
    /// Open `info` and claim the interface with a bulk OUT endpoint (the
    /// lowest-numbered one, or `want_iface`). `want_out` picks the endpoint.
    pub fn open(
        info: &nusb::DeviceInfo,
        want_iface: Option<u8>,
        want_out: Option<u8>,
    ) -> Result<BulkLink, String> {
        let device = info.open().wait().map_err(|e| driver_hint(&e.to_string()))?;
        let (num, out_ep, in_ep) = {
            let cfg = device
                .active_configuration()
                .map_err(|e| format!("reading USB descriptors: {e}"))?;
            let mut pick = None;
            for alt in cfg.interface_alt_settings() {
                if alt.alternate_setting() != 0 {
                    continue;
                }
                if want_iface.is_some_and(|w| w != alt.interface_number()) {
                    continue;
                }
                let mut o = None;
                let mut i = None;
                for ep in alt.endpoints() {
                    if ep.transfer_type() != nusb::descriptors::TransferType::Bulk {
                        continue;
                    }
                    let a = ep.address();
                    if a & 0x80 == 0 {
                        if want_out.is_none_or(|w| w == a) && o.is_none() {
                            o = Some(a);
                        }
                    } else if i.is_none() {
                        i = Some(a);
                    }
                }
                if let Some(o) = o {
                    pick = Some((alt.interface_number(), o, i));
                    break;
                }
            }
            pick.ok_or("no bulk endpoint on this device")?
        };
        let iface = device
            .claim_interface(num)
            .wait()
            .map_err(|e| driver_hint(&e.to_string()))?;
        let out = iface
            .endpoint::<Bulk, Out>(out_ep)
            .map_err(|e| format!("endpoint {out_ep:#04x}: {e}"))?;
        let inp = in_ep.and_then(|a| iface.endpoint::<Bulk, In>(a).ok());
        Ok(BulkLink { _device: device, iface, out, inp, more_ifaces: Vec::new(), more_out: Vec::new(), more_in: Vec::new() })
    }

    /// Send `data` as one transfer, followed by a zero-length packet when
    /// `zlp` and it ends on a packet boundary.
    pub fn write(&mut self, data: &[u8], timeout: Duration, zlp: bool) -> Result<(), String> {
        let mut buf = self.out.allocate(data.len());
        buf.extend_from_slice(data);
        self.out.submit(buf);
        let c = self
            .out
            .wait_next_complete(timeout)
            .ok_or_else(|| self.timed_out())?;
        c.status.map_err(|e| format!("USB write: {e}"))?;
        let mps = self.out.max_packet_size().max(1);
        if zlp && !data.is_empty() && data.len() % mps == 0 {
            let buf = self.out.allocate(0);
            self.out.submit(buf);
            let c = self.out.wait_next_complete(timeout).ok_or("USB write timed out")?;
            c.status.map_err(|e| format!("USB write: {e}"))?;
        }
        Ok(())
    }

    /// `data` in transfers of at most `chunk` bytes.
    pub fn write_chunked(&mut self, data: &[u8], chunk: usize, timeout: Duration, zlp: bool) -> Result<(), String> {
        let n = data.len().div_ceil(chunk).max(1);
        for (i, c) in data.chunks(chunk.max(1)).enumerate() {
            self.write(c, timeout, zlp && i + 1 == n)?;
        }
        Ok(())
    }

    /// One read of up to `max` bytes (rounded up to whole packets).
    pub fn read(&mut self, max: usize, timeout: Duration) -> Result<Vec<u8>, String> {
        let inp = self.inp.as_mut().ok_or("no IN endpoint")?;
        let mps = inp.max_packet_size().max(1);
        let buf = inp.allocate(max.div_ceil(mps) * mps);
        inp.submit(buf);
        match inp.wait_next_complete(timeout) {
            Some(c) => {
                c.status.map_err(|e| format!("USB read: {e}"))?;
                let mut v = c.buffer.into_vec();
                v.truncate(c.actual_len);
                Ok(v)
            }
            None => {
                inp.cancel_all();
                let _ = inp.wait_next_complete(Duration::from_millis(100));
                Err("no answer from the screen".into())
            }
        }
    }

    /// The claimed interface that holds endpoint `addr` (claiming it on
    /// first use when it is not the one `open` picked).
    fn iface_with(&mut self, addr: u8) -> Result<nusb::Interface, String> {
        let num = {
            let cfg = self
                ._device
                .active_configuration()
                .map_err(|e| format!("reading USB descriptors: {e}"))?;
            cfg.interface_alt_settings()
                .filter(|a| a.alternate_setting() == 0)
                .find(|a| a.endpoints().any(|e| e.address() == addr))
                .map(|a| a.interface_number())
                .ok_or_else(|| format!("no endpoint {addr:#04x} on this device"))?
        };
        if num == self.iface.interface_number() {
            return Ok(self.iface.clone());
        }
        if let Some(i) = self.more_ifaces.iter().find(|i| i.interface_number() == num) {
            return Ok(i.clone());
        }
        let i = self
            ._device
            .claim_interface(num)
            .wait()
            .map_err(|e| driver_hint(&e.to_string()))?;
        self.more_ifaces.push(i.clone());
        Ok(i)
    }

    /// As `write` (no zero-length packet), on another bulk OUT endpoint.
    pub fn write_to(&mut self, addr: u8, data: &[u8], timeout: Duration) -> Result<(), String> {
        if addr == self.out.endpoint_address() {
            return self.write(data, timeout, false);
        }
        if !self.more_out.iter().any(|(a, _)| *a == addr) {
            let ep = self
                .iface_with(addr)?
                .endpoint::<Bulk, Out>(addr)
                .map_err(|e| format!("endpoint {addr:#04x}: {e}"))?;
            self.more_out.push((addr, ep));
        }
        let ep = &mut self.more_out.iter_mut().find(|(a, _)| *a == addr).unwrap().1;
        let mut buf = ep.allocate(data.len());
        buf.extend_from_slice(data);
        ep.submit(buf);
        match ep.wait_next_complete(timeout) {
            Some(c) => c.status.map_err(|e| format!("USB write: {e}")),
            None => {
                ep.cancel_all();
                let _ = ep.wait_next_complete(Duration::from_millis(100));
                Err("the screen stopped taking data".into())
            }
        }
    }

    /// As `read`, on another bulk IN endpoint.
    pub fn read_from(&mut self, addr: u8, max: usize, timeout: Duration) -> Result<Vec<u8>, String> {
        if self.inp.as_ref().is_some_and(|i| i.endpoint_address() == addr) {
            return self.read(max, timeout);
        }
        if !self.more_in.iter().any(|(a, _)| *a == addr) {
            let ep = self
                .iface_with(addr)?
                .endpoint::<Bulk, In>(addr)
                .map_err(|e| format!("endpoint {addr:#04x}: {e}"))?;
            self.more_in.push((addr, ep));
        }
        let ep = &mut self.more_in.iter_mut().find(|(a, _)| *a == addr).unwrap().1;
        let mps = ep.max_packet_size().max(1);
        let buf = ep.allocate(max.div_ceil(mps) * mps);
        ep.submit(buf);
        match ep.wait_next_complete(timeout) {
            Some(c) => {
                c.status.map_err(|e| format!("USB read: {e}"))?;
                let mut v = c.buffer.into_vec();
                v.truncate(c.actual_len);
                Ok(v)
            }
            None => {
                ep.cancel_all();
                let _ = ep.wait_next_complete(Duration::from_millis(100));
                Err("no answer from the screen".into())
            }
        }
    }

    /// Vendor or class control transfer addressed to our interface.
    pub fn control_out(&self, class: bool, request: u8, value: u16, index: u16, data: &[u8]) -> Result<(), String> {
        self.iface
            .control_out(
                ControlOut {
                    control_type: if class { ControlType::Class } else { ControlType::Vendor },
                    recipient: Recipient::Interface,
                    request,
                    value,
                    index,
                    data,
                },
                Duration::from_millis(1000),
            )
            .wait()
            .map_err(|e| format!("USB control: {e}"))
    }

    fn timed_out(&mut self) -> String {
        self.out.cancel_all();
        let _ = self.out.wait_next_complete(Duration::from_millis(100));
        "the screen stopped taking data".into()
    }
}

/// Windows answers "access denied" or "not supported" when the device has no
/// WinUSB driver; say so in words.
fn driver_hint(e: &str) -> String {
    let l = e.to_ascii_lowercase();
    if l.contains("not supported") || l.contains("access") || l.contains("driver") || l.contains("not found") {
        format!("{e}. This screen needs the WinUSB driver (another program may also be holding it).")
    } else {
        e.to_string()
    }
}

/// Present COM ports with the USB id of the device behind each:
/// (port, vid, pid).
#[cfg(windows)]
pub fn com_ports() -> Vec<(String, u16, u16)> {
    let present = crate::devices::comport::present();
    let Ok(usb) = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Enum\USB")
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in usb.enum_keys().flatten() {
        let up = dev.to_ascii_uppercase();
        let hex = |tag: &str| {
            up.find(tag)
                .and_then(|i| up.get(i + tag.len()..i + tag.len() + 4))
                .and_then(|s| u16::from_str_radix(s, 16).ok())
        };
        let (Some(vid), Some(pid)) = (hex("VID_"), hex("PID_")) else { continue };
        let Ok(d) = usb.open_subkey(&dev) else { continue };
        for inst in d.enum_keys().flatten() {
            if let Ok(p) = d.open_subkey(format!(r"{inst}\Device Parameters")) {
                if let Ok(name) = p.get_value::<String, _>("PortName") {
                    if present.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                        out.push((name, vid, pid));
                    }
                }
            }
        }
    }
    out
}

#[cfg(not(windows))]
pub fn com_ports() -> Vec<(String, u16, u16)> {
    Vec::new()
}
