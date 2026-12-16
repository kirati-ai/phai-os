//! The TPM through the kernel: /dev/tpmrm0 (the kernel's resource manager, which flushes what a
//! closed file left behind), else /dev/tpm0. One write is one command, one read its answer.

use crate::{Error, Result, Transport, MAX_MESSAGE};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};

pub struct Device(File);

impl Device {
    pub fn open() -> Result<Device> {
        let mut last = String::new();
        for p in ["/dev/tpmrm0", "/dev/tpm0"] {
            match OpenOptions::new().read(true).write(true).open(p) {
                Ok(f) => return Ok(Device(f)),
                Err(e) => last = format!("{p}: {e}"),
            }
        }
        Err(Error::Io(format!("no TPM ({last})")))
    }

    /// Whether the kernel sees a TPM 2.0 at all.
    pub fn present() -> bool {
        std::path::Path::new("/dev/tpmrm0").exists()
            || std::fs::read_to_string("/sys/class/tpm/tpm0/tpm_version_major").is_ok_and(|v| v.trim() == "2")
    }
}

impl Transport for Device {
    fn transmit(&mut self, command: &[u8]) -> Result<Vec<u8>> {
        self.0.write_all(command).map_err(|e| Error::Io(format!("to the TPM: {e}")))?;
        let mut buf = vec![0u8; MAX_MESSAGE];
        let n = self.0.read(&mut buf).map_err(|e| Error::Io(format!("from the TPM: {e}")))?;
        buf.truncate(n);
        Ok(buf)
    }
}
