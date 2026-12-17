//! Log the external input devices the compositor reports, as they come and
//! go: `cargo run --example input_devices`. Needs a compositor offering
//! `mx_input_device_manager_v1`; the logging is `InputDevicesModule`'s own.

use mecha_wayland::prelude::*;

fn main() -> std::process::ExitCode {
    let mut app = App::new();
    app.add_module(RingModule::default())
        .add_module(WaylandModule::new())
        .add_module(InputDevicesModule)
        .system(|app, _: &InputDevicesChanged| {
            let devices = app.resource::<InputDevices>();
            println!(
                "{} device(s), physical keyboard: {}",
                devices.iter().count(),
                devices.has_keyboard()
            );
        });
    app.run()
}
