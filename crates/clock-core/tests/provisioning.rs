use clock_core::provisioning::{
    parse_command, parse_response, response_line, ProvisionError, WifiCredentials,
    WifiLineReceiver, WifiResponse, COMMAND_PREFIX, FRAME_TIMEOUT, MAX_LINE_BYTES, RESPONSE_PREFIX,
};
use std::time::Duration;

#[test]
fn commands_validate_and_never_include_input_in_errors() {
    let credentials = WifiCredentials::new("Home WiFi".into(), "a\"b\\cdef".into()).unwrap();
    let line = credentials.command_line().unwrap();
    let decoded = parse_command(&line[..line.len() - 1]).unwrap().unwrap();
    assert_eq!(decoded.ssid(), "Home WiFi");
    assert_eq!(decoded.password(), "a\"b\\cdef");
    assert!(parse_command(b"unrelated boot log").is_none());
    for input in [
        &b"ESPCLOCK-WIFI {"[..],
        &b"ESPCLOCK-WIFI {\"ssid\":\"x\",\"password\":\"short\"}"[..],
        &b"ESPCLOCK-WIFI {\"ssid\":\"x\",\"password\":\"\",\"extra\":1}"[..],
        &b"ESPCLOCK-WIFI {\"ssid\":\"x\",\"ssid\":\"y\",\"password\":\"\"}"[..],
        &b"ESPCLOCK-WIFI {\"ssid\":\"\\u0000\",\"password\":\"\"}"[..],
    ] {
        assert!(matches!(
            parse_command(input),
            Some(Err(ProvisionError::Invalid))
        ));
    }
    assert!(WifiCredentials::new("x".repeat(33), "".into()).is_err());
    assert!(WifiCredentials::new("".into(), "".into()).is_err());
    assert!(WifiCredentials::new("x".into(), "p".repeat(64)).is_err());
    assert!(WifiCredentials::new("x".into(), "é".repeat(4)).is_err());
    assert!(WifiCredentials::new("x".into(), "".into()).is_ok());
    assert_eq!(response_line(None), b"ESPCLOCK-WIFI-RES {\"ok\":true}\n");
    assert_eq!(
        response_line(Some(ProvisionError::StorageFailure)),
        b"ESPCLOCK-WIFI-RES {\"ok\":false,\"error\":\"storage_failure\"}\n"
    );
    assert!(response_line(Some(ProvisionError::Invalid)).starts_with(RESPONSE_PREFIX));
}

#[test]
fn responses_are_strict_and_do_not_treat_noise_as_success() {
    assert_eq!(parse_response(b"boot log"), None);
    assert_eq!(
        parse_response(b"ESPCLOCK-WIFI-RES {\"ok\":true}"),
        Some(Ok(WifiResponse::Saved))
    );
    assert_eq!(
        parse_response(b"ESPCLOCK-WIFI-RES {\"ok\":false,\"error\":\"storage_failure\"}"),
        Some(Ok(WifiResponse::Error(ProvisionError::StorageFailure)))
    );
    for input in [
        &b"ESPCLOCK-WIFI-RES {\"ok\":false}"[..],
        &b"ESPCLOCK-WIFI-RES {\"ok\":true,\"error\":\"timeout\"}"[..],
        &b"ESPCLOCK-WIFI-RES {\"ok\":false,\"error\":\"unknown\"}"[..],
        &b"ESPCLOCK-WIFI-RES {\"ok\":true,\"extra\":1}"[..],
    ] {
        assert_eq!(parse_response(input), Some(Err(ProvisionError::Invalid)));
    }
}

#[test]
fn stream_recovers_only_after_line_end_on_overflow_and_timeout() {
    let mut receiver = WifiLineReceiver::default();
    let now = Duration::ZERO;
    for &byte in b"boot log\r\n" {
        assert!(receiver.push(byte, now).is_none());
    }
    let mut oversized = COMMAND_PREFIX.to_vec();
    oversized.resize(MAX_LINE_BYTES + 1, b'x');
    let mut errors = 0;
    for byte in oversized {
        if let Some(result) = receiver.push(byte, now) {
            assert!(matches!(result, Err(ProvisionError::TooLong)));
            errors += 1;
        }
    }
    let command = WifiCredentials::new("net".into(), "password".into())
        .unwrap()
        .command_line()
        .unwrap();
    for &byte in &command {
        assert!(receiver.push(byte, now).is_none());
    }
    assert_eq!(errors, 1);
    for &byte in COMMAND_PREFIX {
        assert!(receiver.push(byte, now).is_none());
    }
    assert_eq!(
        receiver.expire(FRAME_TIMEOUT),
        Some(ProvisionError::Timeout)
    );
    for &byte in &command {
        assert!(receiver.push(byte, FRAME_TIMEOUT).is_none());
    }
    let mut parsed = None;
    for &byte in &command {
        if let Some(result) = receiver.push(byte, FRAME_TIMEOUT) {
            parsed = Some(result.unwrap());
        }
    }
    assert_eq!(parsed.unwrap().ssid(), "net");
}

#[test]
fn crlf_and_exact_timeout_boundary_are_supported() {
    let mut receiver = WifiLineReceiver::default();
    let frame = b"ESPCLOCK-WIFI {\"ssid\":\"net\",\"password\":\"\"}\r\n";
    let mut seen = false;
    for &byte in frame {
        if let Some(result) = receiver.push(byte, Duration::ZERO) {
            assert_eq!(result.unwrap().ssid(), "net");
            seen = true;
        }
    }
    assert!(seen);
    for &byte in COMMAND_PREFIX {
        assert!(receiver.push(byte, Duration::ZERO).is_none());
    }
    assert_eq!(
        receiver.expire(FRAME_TIMEOUT - Duration::from_millis(1)),
        None
    );
    assert_eq!(
        receiver.expire(FRAME_TIMEOUT),
        Some(ProvisionError::Timeout)
    );
    assert_eq!(receiver.expire(FRAME_TIMEOUT), None);
}

#[test]
fn crlf_is_not_counted_against_the_frame_limit() {
    let mut receiver = WifiLineReceiver::default();
    let mut frame = b"ESPCLOCK-WIFI {\"ssid\":\"net\",\"password\":\"\"}".to_vec();
    frame.resize(MAX_LINE_BYTES, b' ');
    frame.extend_from_slice(b"\r\n");
    let mut parsed = None;
    for byte in frame {
        if let Some(result) = receiver.push(byte, Duration::ZERO) {
            parsed = Some(result.unwrap());
        }
    }
    assert_eq!(parsed.unwrap().ssid(), "net");
}
