//! Real Linux `/dev/uinput` virtual keyboard + mouse device with graceful View-Only fallback.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::io::AsRawFd;

use vireo_proto::InputEvent;

use crate::{InputBackend, InputInjector};

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;

const SYN_REPORT: u16 = 0x00;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const REL_HWHEEL: u16 = 0x06;
const REL_WHEEL: u16 = 0x08;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;

const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;

const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
const UI_SET_ABSBIT: libc::c_ulong = 0x4004_5567;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_ABS_SETUP: libc::c_ulong = 0x401c_5504;

const BUS_VIRTUAL: u16 = 0x06;
const ABS_MAX: i32 = 32767;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [libc::c_char; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    _pad: u16,
    absinfo: InputAbsinfo,
}

#[repr(C)]
struct RawInputEvent {
    tv_sec: libc::time_t,
    tv_usec: libc::suseconds_t,
    kind: u16,
    code: u16,
    value: i32,
}

pub struct LinuxInputDevice {
    file: Option<File>,
    backend: InputBackend,
}

impl LinuxInputDevice {
    /// Opens `/dev/uinput` and registers a virtual keyboard + pointer.
    /// Falls back cleanly to `InputBackend::ViewOnly` when `/dev/uinput` is not writable.
    pub fn open_or_view_only() -> Self {
        match Self::try_open_uinput() {
            Ok(file) => Self {
                file: Some(file),
                backend: InputBackend::Uinput,
            },
            Err(_) => Self {
                file: None,
                backend: InputBackend::ViewOnly,
            },
        }
    }

    pub fn is_writable(&self) -> bool {
        self.backend == InputBackend::Uinput
    }

    fn try_open_uinput() -> Result<File, String> {
        let file = OpenOptions::new()
            .write(true)
            .open("/dev/uinput")
            .map_err(|e| format!("open /dev/uinput: {e}"))?;
        let fd = file.as_raw_fd();

        unsafe {
            ioctl_check(fd, UI_SET_EVBIT, EV_KEY as libc::c_int)?;
            ioctl_check(fd, UI_SET_EVBIT, EV_REL as libc::c_int)?;
            ioctl_check(fd, UI_SET_EVBIT, EV_ABS as libc::c_int)?;

            // Register standard keyboard keys (1..=248) + mouse buttons.
            for code in 1..=248 {
                ioctl_check(fd, UI_SET_KEYBIT, code)?;
            }
            for btn in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE, BTN_SIDE, BTN_EXTRA] {
                ioctl_check(fd, UI_SET_KEYBIT, btn as libc::c_int)?;
            }
            for rel in [REL_X, REL_Y, REL_WHEEL, REL_HWHEEL] {
                ioctl_check(fd, UI_SET_RELBIT, rel as libc::c_int)?;
            }
            for abs in [ABS_X, ABS_Y] {
                ioctl_check(fd, UI_SET_ABSBIT, abs as libc::c_int)?;
                let abs_setup = UinputAbsSetup {
                    code: abs,
                    _pad: 0,
                    absinfo: InputAbsinfo {
                        value: 0,
                        minimum: 0,
                        maximum: ABS_MAX,
                        fuzz: 0,
                        flat: 0,
                        resolution: 0,
                    },
                };
                if libc::ioctl(fd, UI_ABS_SETUP, &abs_setup) < 0 {
                    return Err("UI_ABS_SETUP failed".into());
                }
            }

            let mut name = [0 as libc::c_char; 80];
            for (dst, &b) in name.iter_mut().zip(b"Vireo Virtual Input".iter()) {
                *dst = b as libc::c_char;
            }
            let setup = UinputSetup {
                id: InputId {
                    bustype: BUS_VIRTUAL,
                    vendor: 0x1D6B,
                    product: 0x5649,
                    version: 1,
                },
                name,
                ff_effects_max: 0,
            };
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 {
                return Err("UI_DEV_SETUP failed".into());
            }
            if libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err("UI_DEV_CREATE failed".into());
            }
        }

        Ok(file)
    }

    fn emit(&mut self, kind: u16, code: u16, value: i32) -> Result<(), String> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| "view-only mode: /dev/uinput not writable".to_string())?;
        let ev = RawInputEvent {
            tv_sec: 0,
            tv_usec: 0,
            kind,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&ev as *const RawInputEvent) as *const u8,
                std::mem::size_of::<RawInputEvent>(),
            )
        };
        file.write_all(bytes).map_err(|e| e.to_string())
    }

    fn sync(&mut self) -> Result<(), String> {
        self.emit(EV_SYN, SYN_REPORT, 0)
    }
}

impl Drop for LinuxInputDevice {
    fn drop(&mut self) {
        if let Some(ref file) = self.file {
            unsafe {
                let _ = libc::ioctl(file.as_raw_fd(), UI_DEV_DESTROY);
            }
        }
    }
}

impl InputInjector for LinuxInputDevice {
    fn backend(&self) -> InputBackend {
        self.backend
    }

    fn inject(&mut self, event: &InputEvent) -> Result<(), String> {
        if self.backend == InputBackend::ViewOnly {
            return Err("view-only mode: /dev/uinput not writable".into());
        }
        match *event {
            InputEvent::MouseMoveAbs { x, y } => {
                let ax = (x.clamp(0.0, 1.0) * ABS_MAX as f32).round() as i32;
                let ay = (y.clamp(0.0, 1.0) * ABS_MAX as f32).round() as i32;
                self.emit(EV_ABS, ABS_X, ax)?;
                self.emit(EV_ABS, ABS_Y, ay)?;
                self.sync()
            }
            InputEvent::MouseMoveRel { dx, dy } => {
                if dx != 0 {
                    self.emit(EV_REL, REL_X, dx)?;
                }
                if dy != 0 {
                    self.emit(EV_REL, REL_Y, dy)?;
                }
                self.sync()
            }
            InputEvent::MouseButton { button, pressed } => {
                let code = match button {
                    1 => BTN_LEFT,
                    2 => BTN_MIDDLE,
                    3 => BTN_RIGHT,
                    4 => BTN_SIDE,
                    5 => BTN_EXTRA,
                    _ => BTN_LEFT,
                };
                self.emit(EV_KEY, code, i32::from(pressed))?;
                self.sync()
            }
            InputEvent::MouseWheel { dx, dy } => {
                if dy != 0 {
                    self.emit(EV_REL, REL_WHEEL, dy)?;
                }
                if dx != 0 {
                    self.emit(EV_REL, REL_HWHEEL, dx)?;
                }
                self.sync()
            }
            InputEvent::Key { scancode, pressed } => {
                self.emit(EV_KEY, scancode as u16, i32::from(pressed))?;
                self.sync()
            }
        }
    }
}

unsafe fn ioctl_check(fd: libc::c_int, req: libc::c_ulong, val: libc::c_int) -> Result<(), String> {
    if unsafe { libc::ioctl(fd, req, val) } < 0 {
        Err(format!("ioctl 0x{req:x} failed"))
    } else {
        Ok(())
    }
}
