//! This example shows how to use USB (Universal Serial Bus) in the RP2040 chip.
//!
//! This creates a USB serial port that echos.

#![no_std]
#![no_main]

use defmt::{panic, unwrap};
use embassy_executor::Spawner;
use embassy_rp::bind_interrupts;
use embassy_rp::gpio::{Flex, Input, Level, Output, Pull};
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Driver, Instance, InterruptHandler};
use embassy_time::Timer;
use embassy_usb::UsbDevice;
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::driver::EndpointError;
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

struct Controls<'a> {
    on_off: Flex<'a>,
    up: Flex<'a>,
    down: Flex<'a>,
    mode: Flex<'a>,
    state: Input<'a>,
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    // Create the driver, from the HAL.
    let driver = Driver::new(p.USB, Irqs);

    // Get pin outs
    let mut on_off = Flex::new(p.PIN_0);
    let mut up = Flex::new(p.PIN_1);
    let mut down = Flex::new(p.PIN_2);
    let mut mode = Flex::new(p.PIN_3);
    let mut _lang = Flex::new(p.PIN_4);

    on_off.set_as_input();
    up.set_as_input();
    down.set_as_input();
    mode.set_as_input();

    // Get pin ins
    let state = Input::new(p.PIN_5, Pull::None);

    let mut outputs = Controls {
        on_off,
        up,
        down,
        mode,
        state,
    };

    // Create embassy-usb Config
    let config = {
        let mut config = embassy_usb::Config::new(0xc0de, 0xcafe);
        config.manufacturer = Some("Embassy");
        config.product = Some("USB-serial example");
        config.serial_number = Some("12345678");
        config.max_power = 100;
        config.max_packet_size_0 = 64;
        config
    };

    // Create embassy-usb DeviceBuilder using the driver and config.
    // It needs some buffers for building the descriptors.
    let mut builder = {
        static CONFIG_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
        static BOS_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
        static CONTROL_BUF: StaticCell<[u8; 64]> = StaticCell::new();

        let builder = embassy_usb::Builder::new(
            driver,
            config,
            CONFIG_DESCRIPTOR.init([0; 256]),
            BOS_DESCRIPTOR.init([0; 256]),
            &mut [], // no msos descriptors
            CONTROL_BUF.init([0; 64]),
        );
        builder
    };

    // Create classes on the builder.
    let mut class = {
        static STATE: StaticCell<State> = StaticCell::new();
        let state = STATE.init(State::new());
        CdcAcmClass::new(&mut builder, state, 64)
    };

    // Build the builder.
    let usb = builder.build();

    // Run the USB device.
    spawner.spawn(unwrap!(usb_task(usb)));

    // Do stuff with the class!
    loop {
        class.wait_connection().await;
        let _ = handle_usb(&mut class, &mut outputs).await;
    }
}

type MyUsbDriver = Driver<'static, USB>;
type MyUsbDevice = UsbDevice<'static, MyUsbDriver>;

#[embassy_executor::task]
async fn usb_task(mut usb: MyUsbDevice) -> ! {
    usb.run().await
}

struct Disconnected {}

impl From<EndpointError> for Disconnected {
    fn from(val: EndpointError) -> Self {
        match val {
            EndpointError::BufferOverflow => panic!("Buffer overflow"),
            EndpointError::Disabled => Disconnected {},
        }
    }
}

async fn handle_usb<'d, T: Instance + 'd>(
    class: &mut CdcAcmClass<'d, Driver<'d, T>>,
    outputs: &mut Controls<'d>,
) -> Result<(), Disconnected> {
    let mut buf = [0; 64];
    loop {
        let n = class.read_packet(&mut buf).await?;
        let data = &buf[..n];

        // ERROR: No instruction
        if data.is_empty() {
            continue;
        }

        let instr = data[0];

        match instr {
            // Halt any current shock cycle
            b'H' => {
                // Power off the device if powered on
                if outputs.state.is_high() {
                    toggle_button(&mut outputs.on_off).await;
                }
            }

            // Begin a shock cycle (Reboot, Set Mode, Set Level)
            b'B' => {
                // ERROR: Must specify an additional 2 bytes for the level and mode value
                if data.len() < 3 {
                    class.write_packet(b"e\x00").await?;
                    continue;
                }

                let level = data[1];
                let mode = data[2];

                // ERROR: Level is outside of allowed range
                if level > 15 {
                    class.write_packet(b"e\x01").await?;
                    continue;
                }

                // ERROR: Invalid mode value
                if mode > 7 {
                    class.write_packet(b"e\x02").await?;
                    continue;
                }

                if level == 0 {
                    // Power off device if its detected as on
                    if outputs.state.is_high() {
                        toggle_button(&mut outputs.on_off).await;
                        outputs.state.wait_for_low().await;
                    }

                    continue;
                }

                // Turn the device OFF if its already on to reset state
                if outputs.state.is_high() {
                    toggle_button(&mut outputs.on_off).await;
                    outputs.state.wait_for_low().await;
                    Timer::after_millis(1000).await;
                }

                // Turn device ON
                toggle_button(&mut outputs.on_off).await;
                Timer::after_millis(1000).await;

                if mode > 0 {
                    // Press the mode toggle until we reach the desired mode
                    for _ in 0..mode {
                        toggle_button(&mut outputs.mode).await;
                        Timer::after_millis(100).await;
                    }
                }

                // Press the up button until we reach the desired level
                for _ in 0..level {
                    toggle_button(&mut outputs.up).await;
                    Timer::after_millis(100).await;
                }

                Timer::after_millis(150).await;

                // Write back done message
                class.write_packet(b"d").await?;
            }

            _instr => {
                // Unknown instruction
                class.write_packet(b"u").await?;
            }
        }
    }
}

/// Pull a output to low briefly before returning it to high
/// on outputs that are simulating a button press
async fn toggle_button(output: &mut Flex<'_>) {
    output.set_as_output();
    output.set_low();
    Timer::after_millis(100).await;
    output.set_as_input();
}
