use clap::Parser;
use serde::Deserialize;
use serialport::{SerialPort, SerialPortType};
use std::time::Duration;
use thiserror::Error;
use tiny_http::{Method, Response, StatusCode};

const VID: u16 = 0xc0de;
const PID: u16 = 0xcafe;

/// Zappy control server
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Port to bind the http server on
    #[arg(short, long, default_value_t = 8537)]
    port: u16,
}

fn main() {
    let args = Args::parse();
    let addr = format!("0.0.0.0:{}", args.port);

    let server = tiny_http::Server::http(&addr).expect("failed to bind http server");

    println!("server started on {addr}");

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
        .timeout(Duration::from_secs(30))
        .open()
        .expect("failed to open port");

    let mut body = [0u8; 1024];

    loop {
        let mut request = match server.recv() {
            Ok(rq) => rq,
            Err(error) => {
                eprintln!("error: {error}");
                break;
            }
        };

        if !matches!(request.method(), Method::Post) {
            eprintln!("ignoring unexpected non post request");
            continue;
        }

        match request.url() {
            "/zap" => {
                // Request should have a body
                let body_length = match request.body_length() {
                    Some(value) => value,
                    None => {
                        _ = request.respond(Response::new_empty(StatusCode(400)));
                        continue;
                    }
                };

                // Payload is too large
                if body_length > body.len() {
                    _ = request.respond(Response::new_empty(StatusCode(413)));
                    continue;
                }

                // Read request body
                let buffer = &mut body[..body_length];
                if let Err(error) = request.as_reader().read_exact(buffer) {
                    eprintln!("error reading request body: {error}");
                    continue;
                }

                let zap_request: ZapRequest = match serde_json::from_slice(buffer) {
                    Ok(value) => value,
                    Err(error) => {
                        _ = request.respond(Response::new_empty(StatusCode(400)));
                        eprintln!("error parsing request body: {error}");
                        continue;
                    }
                };

                if let Err(error) = start_zap(port.as_mut(), zap_request.level, zap_request.mode) {
                    _ = request.respond(Response::new_empty(StatusCode(500)));
                    eprintln!("failed to zap: {error}");
                    continue;
                }

                _ = request.respond(Response::new_empty(StatusCode(200)));
            }

            "/halt" => {
                if let Err(error) = halt(port.as_mut()) {
                    _ = request.respond(Response::new_empty(StatusCode(500)));
                    eprintln!("failed to halt: {error}");
                    continue;
                }

                _ = request.respond(Response::new_empty(StatusCode(200)));
            }

            other => {
                eprintln!("unknown endpoint used: {other}");
                _ = request.respond(Response::new_empty(StatusCode(400)));
            }
        }
    }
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

#[derive(Debug, Deserialize)]
struct ZapRequest {
    level: Level,
    mode: Mode,
}

#[derive(Debug, Error)]
#[error("level {0} exceeds the maximum level of 15")]
struct LevelLimitError(u8);

#[derive(Debug, Deserialize)]
#[serde(try_from = "u8")]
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
#[derive(Debug, Eq, PartialEq, Deserialize)]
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
