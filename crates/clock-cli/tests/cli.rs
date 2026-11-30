use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Image(PathBuf);
impl Image {
    fn new(data: &[u8]) -> Self {
        let path = std::env::temp_dir().join(format!(
            "clock-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, data).unwrap();
        Self(path)
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}

fn app() -> Vec<u8> {
    let mut data = vec![0; 288];
    data[0] = 0xe9;
    data[1] = 1;
    data[28..32].copy_from_slice(&256u32.to_le_bytes());
    data[32..36].copy_from_slice(&[0x32, 0x54, 0xcd, 0xab]);
    data[80..90].copy_from_slice(b"esp-clock\0");
    data
}

fn command(host: &str, image: &Image) -> Output {
    Command::new(env!("CARGO_BIN_EXE_clock-cli"))
        .args(["deploy-ota", "--host", host, "--image"])
        .arg(&image.0)
        .output()
        .unwrap()
}

fn mock(response: &'static [u8], expected: Vec<u8>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut head = Vec::new();
        let mut byte = [0];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
            assert!(head.len() < 8192);
        }
        let head = String::from_utf8(head).unwrap();
        assert!(head.starts_with("POST /api/ota HTTP/1.1\r\n"));
        assert!(head
            .to_ascii_lowercase()
            .contains("content-type: application/octet-stream\r\n"));
        assert!(head
            .to_ascii_lowercase()
            .contains(&format!("content-length: {}\r\n", expected.len())));
        assert!(!head.to_ascii_lowercase().contains("transfer-encoding:"));
        let mut body = vec![0; expected.len()];
        stream.read_exact(&mut body).unwrap();
        assert_eq!(body, expected);
        stream.write_all(response).unwrap();
    });
    (address, task)
}

fn run_with_response(response: &'static [u8], succeeds: bool) -> Output {
    let data = app();
    let image = Image::new(&data);
    let (host, task) = mock(response, data);
    let output = command(&host, &image);
    task.join().unwrap();
    assert_eq!(
        output.status.success(),
        succeeds,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn posts_exact_app_image_and_accepts_firmware_response() {
    run_with_response(
        b"HTTP/1.1 200 OK\r\nContent-Length: 28\r\n\r\n{\"ok\":true,\"rebooting\":true}",
        true,
    );
}

#[test]
fn positional_host_is_supported() {
    let data = app();
    let image = Image::new(&data);
    let (host, task) = mock(
        b"HTTP/1.1 200 OK\r\nContent-Length: 28\r\n\r\n{\"ok\":true,\"rebooting\":true}",
        data,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_clock-cli"))
        .args(["deploy-ota", &host, "--image"])
        .arg(&image.0)
        .output()
        .unwrap();
    task.join().unwrap();
    assert!(output.status.success());
}

#[test]
fn accepts_chunked_response() {
    run_with_response(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1c\r\n{\"ok\":true,\"rebooting\":true}\r\n0\r\n\r\n", true);
}

#[test]
fn rejects_bad_http_and_json_and_incomplete_responses() {
    for response in [
        b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n".as_slice(),
        b"HTTP/1.1 302 Found\r\nContent-Length: 28\r\n\r\n{\"ok\":true,\"rebooting\":true}",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nbad",
        b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\n{\"ok\":false}",
        b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"ok\":false,\"error\":\"invalid\"}",
        b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\n\r\n{\"ok\":true,\"rebooting\":true}",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1c\r\n{\"ok\":true,\"rebooting\":true}\r\n",
        b"",
    ] {
        run_with_response(response, false);
    }
}

#[test]
fn reports_device_ota_errors_without_control_characters() {
    for response in [
        b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n{\"error\":\"invalid\\nimage\"}".as_slice(),
        b"HTTP/1.1 500 Internal Server Error\r\nConnection: close\r\n\r\n{\"error\":\"invalid\\nimage\"}",
    ] {
        let output = run_with_response(response, false);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("invalidimage"), "{stderr}");
        assert!(!stderr.contains("invalid\nimage"));
    }
}

#[test]
fn dropped_connection_fails_without_reporting_success() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.shutdown(std::net::Shutdown::Both).unwrap();
    });
    let mut data = app();
    data.resize(0x1f0000, 0);
    let output = command(&host, &Image::new(&data));
    task.join().unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("accepted"));
}

#[test]
fn rejects_local_images_before_network_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let mut corrupt = app();
    corrupt[0] = 0;
    let mut wrong_chip = app();
    wrong_chip[12] = 1;
    let mut wrong_family = app();
    wrong_family[80..90].copy_from_slice(b"other-app\0");
    for data in [
        vec![],
        vec![0; 4],
        corrupt,
        wrong_chip,
        wrong_family,
        vec![0; 0x1f0001],
        vec![0; 0x400000],
    ] {
        let image = Image::new(&data);
        assert!(!command(&host, &image).status.success());
    }
    let missing = Image::new(&app());
    fs::remove_file(&missing.0).unwrap();
    assert!(!command(&host, &missing).status.success());
    fs::write(&missing.0, []).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn help_and_invalid_options_do_not_access_a_device() {
    for args in [
        vec!["--help"],
        vec!["provision-wifi", "--help"],
        vec!["deploy-ota", "--help"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_clock-cli"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("Usage: clock-cli"));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_clock-cli"))
        .args(["provision-wifi", "--password"])
        .output()
        .unwrap();
    assert!(!output.status.success());
}
