use std::{
    io::{Read, Write},
    thread::sleep,
    time::Duration,
};

use serialport::{SerialPort, SerialPortType};
use thiserror::Error;

const VID: u16 = 0xc0de;
const PID: u16 = 0xcafe;

fn main() {
    let ports = serialport::available_ports().expect("no serial ports found");
    let target_port = ports
        .into_iter()
        .find(|port| match &port.port_type {
            SerialPortType::UsbPort(usb_port_info) => {
                usb_port_info.vid == VID && usb_port_info.pid == PID
            }
            _ => false,
        })
        .expect("device serial port not found");

    let mut port = serialport::new(target_port.port_name, 115_200)
        .timeout(Duration::from_secs(10))
        .open()
        .expect("failed to open port");

    println!("starting zap");

    start_zap(
        port.as_mut(),
        Level::try_from(15).expect("invalid level requested"),
        Mode::Manipulation,
    )
    .expect("failed to zap");

    println!("zap started");

    sleep(Duration::from_secs(5));

    halt(port.as_mut()).expect("failed to halt");

    println!("done");
}

fn send_command(port: &mut dyn SerialPort, command: &[u8; 4]) -> std::io::Result<[u8; 4]> {
    port.write_all(command)?;

    let mut input: [u8; 4] = [0; 4];
    let count = port.read(input.as_mut_slice())?;
    if count < 4 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "didn't read full 4 byte response",
        ));
    }

    Ok(input)
}

fn start_zap(port: &mut dyn SerialPort, level: Level, mode: Mode) -> std::io::Result<()> {
    let command = [b'B', level.0, mode as u8, 0];
    let _response = send_command(port, &command)?;

    Ok(())
}

fn halt(port: &mut dyn SerialPort) -> std::io::Result<()> {
    let command = [b'H', 0, 0, 0];
    let _response = send_command(port, &command)?;

    Ok(())
}

#[derive(Debug, Error)]
#[error("level {0} exceeds the maximum level of 15")]
struct LevelLimitError(u8);

struct Level(u8);

impl TryFrom<u8> for Level {
    type Error = LevelLimitError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value > 15 {
            return Err(LevelLimitError(value));
        }

        Ok(Self(value))
    }
}

#[repr(u8)]
enum Mode {
    Acupuncture = 0,
    Stroke,
    Massage,
    Cupping,
    Manipulation,
    Scraping,
    WeightReducing,
    Immunotherapy,
}
