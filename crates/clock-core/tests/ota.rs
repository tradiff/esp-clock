use clock_core::ota::{receive_update, valid_esp32_app_prefix, OtaTarget, APP_PREFIX_LEN};
use std::io::Cursor;

fn valid_image(len: usize) -> Vec<u8> {
    let mut image = vec![0x5au8; len];
    image[0] = 0xe9;
    image[1] = 1;
    image[12..14].copy_from_slice(&[0, 0]);
    image[28..32].copy_from_slice(&256u32.to_le_bytes());
    image[32..36].copy_from_slice(&[0x32, 0x54, 0xcd, 0xab]);
    image[80..90].copy_from_slice(b"esp-clock\0");
    image
}

#[derive(Default)]
struct FakeOta {
    slot_size: usize,
    written: Vec<u8>,
    aborted: bool,
    finished: bool,
    fail_write_after: Option<usize>,
    fail_prefix: bool,
}

impl OtaTarget for FakeOta {
    type Handle = usize;

    fn partition_size(&self) -> Result<usize, String> {
        Ok(self.slot_size)
    }

    fn validate_prefix(&self, _prefix: &[u8; APP_PREFIX_LEN]) -> Result<(), String> {
        if self.fail_prefix {
            Err("incompatible chip".into())
        } else {
            Ok(())
        }
    }

    fn begin(&mut self) -> Result<Self::Handle, String> {
        self.written.clear();
        Ok(1)
    }

    fn write(&mut self, _handle: &mut Self::Handle, chunk: &[u8]) -> Result<(), String> {
        if self
            .fail_write_after
            .is_some_and(|limit| self.written.len() + chunk.len() > limit)
        {
            return Err("flash write failed".into());
        }
        self.written.extend_from_slice(chunk);
        Ok(())
    }

    fn abort(&mut self, _handle: Self::Handle) {
        self.aborted = true;
    }

    fn finish(&mut self, _handle: Self::Handle, expected_length: usize) -> Result<(), String> {
        assert_eq!(self.written.len(), expected_length);
        self.finished = true;
        Ok(())
    }
}

#[test]
fn requires_esp32_application_header() {
    let mut header = valid_image(APP_PREFIX_LEN);
    assert!(valid_esp32_app_prefix(&header));
    assert!(!valid_esp32_app_prefix(&header[..287]));
    header[28..32].copy_from_slice(&255u32.to_le_bytes());
    assert!(!valid_esp32_app_prefix(&header));
    header[28..32].copy_from_slice(&256u32.to_le_bytes());
    header[80..90].copy_from_slice(b"other-app\0");
    assert!(!valid_esp32_app_prefix(&header));
    header[80..90].copy_from_slice(b"esp-clock\0");
    header[89] = b'x';
    assert!(!valid_esp32_app_prefix(&header));
    header[89] = 0;
    header[0] = 0xff;
    assert!(!valid_esp32_app_prefix(&header));
    header[0] = 0xe9;
    header[12] = 5;
    assert!(!valid_esp32_app_prefix(&header));
    header[12] = 0;
    header[32] = 0;
    assert!(!valid_esp32_app_prefix(&header));
    header[32] = 0x32;
    header[1] = 0;
    assert!(!valid_esp32_app_prefix(&header));
}

#[test]
fn receive_update_streams_and_aborts_on_truncation_or_write_failure() {
    let image = valid_image(5000);
    let mut target = FakeOta {
        slot_size: 8192,
        ..Default::default()
    };
    receive_update(&mut target, &mut Cursor::new(&image), image.len()).unwrap();
    assert!(target.finished);
    assert!(!target.aborted);
    assert_eq!(target.written, image);

    let mut oversized = FakeOta {
        slot_size: 4096,
        ..Default::default()
    };
    assert!(receive_update(&mut oversized, &mut Cursor::new(&image), image.len()).is_err());
    assert!(!oversized.aborted && oversized.written.is_empty());

    let mut truncated = FakeOta {
        slot_size: 8192,
        ..Default::default()
    };
    assert!(receive_update(
        &mut truncated,
        &mut Cursor::new(&image[..1000]),
        image.len()
    )
    .is_err());
    assert!(truncated.aborted && !truncated.finished);

    let mut failing = FakeOta {
        slot_size: 8192,
        fail_write_after: Some(1024),
        ..Default::default()
    };
    assert!(receive_update(&mut failing, &mut Cursor::new(&image), image.len()).is_err());
    assert!(failing.aborted && !failing.finished);

    let mut wrong_chip = FakeOta {
        slot_size: 8192,
        fail_prefix: true,
        ..Default::default()
    };
    assert!(receive_update(&mut wrong_chip, &mut Cursor::new(&image), image.len()).is_err());
    assert!(!wrong_chip.aborted && wrong_chip.written.is_empty());
}
