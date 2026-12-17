//! `InputDevicesModule` against the fake compositor.

use app::prelude::*;
use wayland::fake::Fake;
use wayland::prelude::*;

const REGISTRY: u32 = 2;

mod op {
    pub const REGISTRY_BIND: u16 = 0;
    pub const DEVICE_DESTROY: u16 = 0;
}
mod ev {
    pub const MANAGER_DEVICE: u16 = 0;
    pub const MANAGER_DONE: u16 = 1;
    pub const DEVICE_KIND: u16 = 0;
    pub const DEVICE_NAME: u16 = 1;
    pub const DEVICE_USB_ID: u16 = 2;
    pub const DEVICE_BUS: u16 = 3;
    pub const DEVICE_DONE: u16 = 4;
    pub const DEVICE_REMOVED: u16 = 5;
}
const KEYBOARD: u32 = 1;
const USB: u32 = 1;

/// Server-created device ids.
const KBD_A: u32 = 0xff00_0001;
const KBD_B: u32 = 0xff00_0002;

#[derive(Default)]
struct Changes(usize);
impl Resource for Changes {}

/// The fake with the manager advertised and `InputDevicesModule` installed:
/// the manager's id.
fn fake() -> (Fake, u32) {
    let mut f = Fake::new(&[("mx_input_device_manager_v1", 1)], |m| m);
    f.app
        .init_resource::<Changes>()
        .system(|app, _: &InputDevicesChanged| app.resource_mut::<Changes>().0 += 1)
        .add_module(InputDevicesModule);
    f.turn();
    let bind = f.expect(REGISTRY, op::REGISTRY_BIND);
    let mut r = bind.reader();
    r.uint();
    r.string();
    r.uint();
    let manager = r.object().unwrap().0;
    (f, manager)
}

/// Announce a USB keyboard with its details, but not its `done`.
fn announce(f: &mut Fake, manager: u32, id: u32, name: &str) {
    f.send(manager, ev::MANAGER_DEVICE, |w| w.new_id(ObjectId(id)));
    f.send(id, ev::DEVICE_KIND, |w| w.uint(KEYBOARD));
    f.send(id, ev::DEVICE_NAME, |w| w.string(name));
    f.send(id, ev::DEVICE_USB_ID, |w| {
        w.uint(0x046d);
        w.uint(0xc31c);
    });
    f.send(id, ev::DEVICE_BUS, |w| w.uint(USB));
}

fn changes(f: &mut Fake) -> usize {
    std::mem::take(&mut f.app.resource_mut::<Changes>().0)
}

#[test]
fn a_keyboard_is_listed_once_its_details_are_done() {
    let (mut f, manager) = fake();
    announce(&mut f, manager, KBD_A, "USB Keyboard");
    f.turn();
    assert!(
        !f.app.resource::<InputDevices>().has_keyboard(),
        "not before done"
    );
    f.send(KBD_A, ev::DEVICE_DONE, |_| {});
    f.send(manager, ev::MANAGER_DONE, |_| {});
    f.turn();
    let devices = f.app.resource::<InputDevices>();
    assert!(devices.is_synced());
    assert!(devices.has_keyboard());
    let d = devices.iter().next().unwrap();
    assert_eq!(d.name, "USB Keyboard");
    assert_eq!(d.usb_id, Some((0x046d, 0xc31c)));
    assert_eq!(d.bus, MxInputDeviceV1Bus::Usb);
    assert_eq!(changes(&mut f), 2, "the device, then the initial list");
}

#[test]
fn a_removed_keyboard_is_unlisted_and_destroyed() {
    let (mut f, manager) = fake();
    announce(&mut f, manager, KBD_A, "USB Keyboard");
    f.send(KBD_A, ev::DEVICE_DONE, |_| {});
    f.send(manager, ev::MANAGER_DONE, |_| {});
    f.turn();
    changes(&mut f);
    f.send(KBD_A, ev::DEVICE_REMOVED, |_| {});
    f.turn();
    assert!(!f.app.resource::<InputDevices>().has_keyboard());
    assert_eq!(changes(&mut f), 1);
    f.expect(KBD_A, op::DEVICE_DESTROY);
}

#[test]
fn one_of_two_keyboards_removed_leaves_a_keyboard() {
    let (mut f, manager) = fake();
    announce(&mut f, manager, KBD_A, "A");
    f.send(KBD_A, ev::DEVICE_DONE, |_| {});
    announce(&mut f, manager, KBD_B, "B");
    f.send(KBD_B, ev::DEVICE_DONE, |_| {});
    f.send(manager, ev::MANAGER_DONE, |_| {});
    f.turn();
    f.send(KBD_A, ev::DEVICE_REMOVED, |_| {});
    f.turn();
    let devices = f.app.resource::<InputDevices>();
    assert!(devices.has_keyboard());
    let names: Vec<_> = devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["B"]);
}

#[test]
fn without_the_global_nothing_is_listed() {
    let mut f = Fake::new(&[], |m| m);
    f.app.add_module(InputDevicesModule);
    f.turn();
    assert!(
        f.requests()
            .iter()
            .all(|r| !(r.sender == ObjectId(REGISTRY) && r.opcode == op::REGISTRY_BIND)),
        "nothing bound"
    );
    let devices = f.app.resource::<InputDevices>();
    assert!(!devices.is_available());
    assert!(!devices.has_keyboard());
}
