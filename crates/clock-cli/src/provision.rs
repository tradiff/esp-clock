use clock_core::provisioning::{parse_response, WifiCredentials, WifiResponse, MAX_LINE_BYTES};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

const RESPONSE_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LINES: usize = 256;

pub fn open_and_send(path: &str, credentials: &WifiCredentials) -> Result<(), String> {
    // Construct and validate before opening USB, which can reset the Device.
    let frame = credentials
        .command_line()
        .map_err(|_| "Invalid WiFi credentials")?;
    eprintln!("Opening USB may reset the Device; waiting for startup.");
    let mut port = serialport::new(path, 115_200)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .dtr_on_open(false)
        .timeout(Duration::from_millis(250))
        .open()
        .map_err(|_| "Could not open serial port")?;
    port.write_request_to_send(false)
        .map_err(|_| "Could not deassert serial RTS")?;
    std::thread::sleep(Duration::from_secs(2));
    port.clear(serialport::ClearBuffer::Input)
        .map_err(|_| "Could not clear stale serial input")?;
    exchange(&mut port, &frame, RESPONSE_TIMEOUT)
}

fn exchange<T: Read + Write>(
    transport: &mut T,
    frame: &[u8],
    timeout: Duration,
) -> Result<(), String> {
    transport
        .write_all(b"\n")
        .map_err(|_| "Serial resynchronization failed")?;
    transport
        .write_all(frame)
        .map_err(|_| "Serial credential write failed")?;
    let start = Instant::now();
    let mut line = Vec::new();
    let mut discarding = false;
    let mut lines = 0;
    let mut chunk = [0u8; 256];
    while start.elapsed() < timeout && lines < MAX_LINES {
        match transport.read(&mut chunk) {
            Ok(0) => return Err("Serial connection closed before a response".into()),
            Ok(count) => {
                for &byte in &chunk[..count] {
                    if byte == b'\n' {
                        lines += 1;
                        if !discarding {
                            if line.last() == Some(&b'\r') {
                                line.pop();
                            }
                            match parse_response(&line) {
                                Some(Ok(WifiResponse::Saved)) => return Ok(()),
                                Some(Ok(WifiResponse::Error(error))) => {
                                    return Err(format!(
                                        "Device rejected WiFi credentials: {error:?}"
                                    ));
                                }
                                _ => {}
                            }
                        }
                        line.clear();
                        discarding = false;
                        if lines >= MAX_LINES {
                            break;
                        }
                    } else if line.len() <= MAX_LINE_BYTES {
                        line.push(byte);
                    } else {
                        discarding = true;
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err("Serial response read failed".into()),
        }
    }
    Err("No valid WiFi response before the serial limit or timeout".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clock_core::provisioning::{response_line, ProvisionError};
    use std::io::{Cursor, Error, ErrorKind};

    struct Fake {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
        read_error: Option<ErrorKind>,
        write_error: bool,
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(kind) = self.read_error {
                return Err(Error::from(kind));
            }
            self.input.read(buf)
        }
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.write_error {
                return Err(Error::from(ErrorKind::BrokenPipe));
            }
            self.output.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn fake(input: Vec<u8>) -> Fake {
        Fake {
            input: Cursor::new(input),
            output: Vec::new(),
            read_error: None,
            write_error: false,
        }
    }

    #[test]
    fn sends_shared_frame_and_skips_boot_noise_and_invalid_lines() {
        let credentials = WifiCredentials::new("example".into(), "12345678".into()).unwrap();
        let frame = credentials.command_line().unwrap();
        let mut input = b"boot log\r\nESPCLOCK-WIFI-RES {bad}\n".to_vec();
        input.extend(vec![b'x'; MAX_LINE_BYTES + 10]);
        input.push(b'\n');
        input.extend(response_line(None));
        let mut serial = fake(input);
        exchange(&mut serial, &frame, Duration::from_secs(1)).unwrap();
        assert_eq!(serial.output, [b"\n".as_slice(), &frame].concat());
    }

    #[test]
    fn reports_fixed_device_errors_without_input() {
        for error in [
            ProvisionError::Invalid,
            ProvisionError::TooLong,
            ProvisionError::Timeout,
            ProvisionError::StorageFailure,
        ] {
            let mut serial = fake(response_line(Some(error)));
            assert!(exchange(&mut serial, b"secret\n", Duration::from_secs(1))
                .unwrap_err()
                .contains(&format!("{error:?}")));
        }
    }

    #[test]
    fn handles_timeout_line_limit_closed_and_io_errors() {
        let mut serial = fake(vec![]);
        serial.read_error = Some(ErrorKind::TimedOut);
        assert!(exchange(&mut serial, b"secret\n", Duration::from_millis(1))
            .unwrap_err()
            .contains("timeout"));
        let mut serial = fake(vec![b'\n'; MAX_LINES]);
        assert!(exchange(&mut serial, b"secret\n", Duration::from_secs(1))
            .unwrap_err()
            .contains("limit"));
        let mut serial = fake(vec![]);
        assert!(exchange(&mut serial, b"secret\n", Duration::from_secs(1))
            .unwrap_err()
            .contains("closed"));
        let mut serial = fake(vec![]);
        serial.read_error = Some(ErrorKind::Other);
        let error = exchange(&mut serial, b"secret\n", Duration::from_secs(1)).unwrap_err();
        assert!(!error.contains("secret"));
        let mut serial = fake(vec![]);
        serial.write_error = true;
        let error = exchange(&mut serial, b"secret\n", Duration::from_secs(1)).unwrap_err();
        assert!(!error.contains("secret"));
    }
}
