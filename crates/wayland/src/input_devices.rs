//! The external input devices attached, through `mx_input_device_manager_v1`,
//! once [`InputDevicesModule`] is installed.
//!
//! - The compositor lists external devices (USB or Bluetooth) of the kinds
//!   it knows, keyboards for now, as soon as they are attached: one entry
//!   per physical device. Built-in buttons and virtual keyboards are never
//!   listed.
//! - Mouse receivers and remotes often declare a whole keyboard's keys and
//!   are listed as keyboards too; telling them apart is the app's to do.
//! - [`InputDevices`] holds what is attached; [`InputDevicesChanged`] is
//!   signalled when a device comes or goes, and once the initial list is
//!   complete ([`InputDevices::is_synced`]).
//! - Each change is logged to stderr.
//!
//! What a device being attached means (hiding an on-screen keyboard while
//! [`InputDevices::has_keyboard`]) is the app's to decide. Without the
//! global (an older compositor, or a sandboxed client), nothing is listed.

use app::prelude::*;

use crate::{
    Globals, MxInputDeviceManagerV1, MxInputDeviceManagerV1Event, MxInputDeviceV1,
    MxInputDeviceV1Bus, MxInputDeviceV1Event, MxInputDeviceV1Kind, Wayland,
};

/// A device came or went, or the initial list is complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputDevicesChanged;
impl Signal for InputDevicesChanged {}

/// One attached device, as the compositor described it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputDevice {
    pub handle: MxInputDeviceV1,
    pub kind: MxInputDeviceV1Kind,
    pub name: String,
    /// USB (vendor, product), when the compositor knows it.
    pub usb_id: Option<(u32, u32)>,
    pub bus: MxInputDeviceV1Bus,
}

/// A device whose details are still arriving.
struct Pending {
    handle: MxInputDeviceV1,
    kind: Option<MxInputDeviceV1Kind>,
    name: String,
    usb_id: Option<(u32, u32)>,
    bus: MxInputDeviceV1Bus,
}

/// The attached devices.
pub struct InputDevices {
    manager: Option<MxInputDeviceManagerV1>,
    devices: Vec<InputDevice>,
    pending: Vec<Pending>,
    synced: bool,
}
impl Resource for InputDevices {}

impl InputDevices {
    /// The compositor offers the device list.
    pub fn is_available(&self) -> bool {
        self.manager.is_some()
    }

    /// The initial list is complete: until then, a device attached before
    /// the app started may still be missing.
    pub fn is_synced(&self) -> bool {
        self.synced
    }

    pub fn iter(&self) -> impl Iterator<Item = &InputDevice> {
        self.devices.iter()
    }

    /// Some keyboard is attached: possibly a receiver that only declares
    /// keyboard keys.
    pub fn has_keyboard(&self) -> bool {
        self.devices
            .iter()
            .any(|d| d.kind == MxInputDeviceV1Kind::Keyboard)
    }
}

/// Inserts [`InputDevices`] and follows the compositor's list. Installs
/// after [`WaylandModule`](crate::WaylandModule).
pub struct InputDevicesModule;

impl Module for InputDevicesModule {
    fn install(self, app: &mut App) {
        if app.has_resource::<InputDevices>() {
            return;
        }
        let manager = {
            let (globals, mut wl) = app.query::<(Res<Globals>, ResMut<Wayland>)>();
            globals.bind_if_offered::<MxInputDeviceManagerV1>(&mut wl, 1)
        };
        if manager.is_none() {
            eprintln!("[input-devices] mx_input_device_manager_v1 is not offered");
        }
        app.insert_resource(InputDevices {
            manager,
            devices: Vec::new(),
            pending: Vec::new(),
            synced: false,
        });
        app.system(on_manager).system(on_device);
    }
}

fn on_manager(app: &mut App, e: &MxInputDeviceManagerV1Event) {
    let devices = &mut *app.resource_mut::<InputDevices>();
    match e {
        MxInputDeviceManagerV1Event::Device { id, .. } => devices.pending.push(Pending {
            handle: *id,
            kind: None,
            name: String::new(),
            usb_id: None,
            bus: MxInputDeviceV1Bus::Unknown,
        }),
        MxInputDeviceManagerV1Event::Done { .. } => {
            devices.synced = true;
            eprintln!(
                "[input-devices] {} attached at start, keyboard: {}",
                devices.devices.len(),
                devices.has_keyboard()
            );
            app.signal(InputDevicesChanged);
        }
    }
}

fn on_device(app: &mut App, e: &MxInputDeviceV1Event) {
    use MxInputDeviceV1Event as E;
    let changed = {
        let (mut devices, mut wl) = app.query::<(ResMut<InputDevices>, ResMut<Wayland>)>();
        match e {
            E::Kind { input_device, kind } => {
                if let Some(p) = pending(&mut devices, *input_device) {
                    p.kind = Some(*kind);
                }
                false
            }
            E::Name { input_device, name } => {
                if let Some(p) = pending(&mut devices, *input_device) {
                    p.name = name.clone();
                }
                false
            }
            E::UsbId {
                input_device,
                vendor,
                product,
            } => {
                if let Some(p) = pending(&mut devices, *input_device) {
                    p.usb_id = Some((*vendor, *product));
                }
                false
            }
            E::Bus { input_device, bus } => {
                if let Some(p) = pending(&mut devices, *input_device) {
                    p.bus = *bus;
                }
                false
            }
            E::Done { input_device } => commit(&mut devices, *input_device),
            E::Removed { input_device } => {
                devices.pending.retain(|p| p.handle != *input_device);
                let gone = devices
                    .devices
                    .iter()
                    .position(|d| d.handle == *input_device)
                    .map(|i| devices.devices.remove(i));
                input_device.destroy(&mut wl);
                match gone {
                    Some(d) => {
                        eprintln!("[input-devices] {:?} detached: {}", d.kind, d.name);
                        true
                    }
                    None => false,
                }
            }
        }
    };
    if changed {
        app.signal(InputDevicesChanged);
    }
}

fn pending(devices: &mut InputDevices, handle: MxInputDeviceV1) -> Option<&mut Pending> {
    devices.pending.iter_mut().find(|p| p.handle == handle)
}

/// The details of `handle` are complete: list it. A device of a kind this
/// client does not know is dropped, unlisted.
fn commit(devices: &mut InputDevices, handle: MxInputDeviceV1) -> bool {
    let Some(i) = devices.pending.iter().position(|p| p.handle == handle) else {
        return false;
    };
    let p = devices.pending.remove(i);
    let Some(kind) = p.kind else {
        return false;
    };
    let usb_id = p
        .usb_id
        .map_or_else(String::new, |(v, d)| format!(" {v:04x}:{d:04x}"));
    eprintln!(
        "[input-devices] {kind:?} attached: {}{usb_id} ({:?})",
        p.name, p.bus
    );
    devices.devices.push(InputDevice {
        handle,
        kind,
        name: p.name,
        usb_id: p.usb_id,
        bus: p.bus,
    });
    true
}
