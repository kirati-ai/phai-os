//! The admin pages on this computer with made-up data, to look at the design (Windows too):
//! `cargo run -p phai-admin --example preview`, then http://127.0.0.1:8099/phai/ (PIN 123456).
//! `PREVIEW_ADMIN=1` signs in as an admin with no code yet: the page ตั้งรหัส 6 หลัก.
//! `PREVIEW_CD=1` shows them as on the CD (the installer), with an install halfway.

use phai_admin::{Admin, BackupDone, BackupFile, Disk, Power, Progress, Status, Work};
use std::io::BufReader;
use std::time::Duration;

struct Fake {
    cd: bool,
}

impl Work for Fake {
    fn status(&self) -> Result<Status, String> {
        Ok(Status {
            machine: phai_sys::Machine {
                os: phai_sys::OsRelease { name: "Phai Server 0.1.0".into(), id: "phai".into(), version: "0.1.0".into() },
                hostname: "phai-office".into(),
                memory: phai_sys::Memory { total_kib: 8_000_000, available_kib: 7_800_000, in_use_kib: 101_000 },
                uptime_seconds: 3 * 86_400 + 4 * 3600 + 120,
                load: [0.02, 0.05, 0.01],
            },
            phaid_rss_kib: 948,
            installed_on: if self.cd { None } else { Some("/dev/nvme0n1".into()) },
        })
    }
    fn backups(&self) -> Vec<BackupFile> {
        (1..=4).map(|d| BackupFile { name: format!("phai-backup-phai-office-202612{:02}-190000-nightly.tar", 5 - d), bytes: 52_000_000 + d * 1_000_000 }).collect()
    }
    fn backup(&self) -> Result<BackupDone, String> {
        Ok(BackupDone { name: "x".into(), files: 476, bytes: 54_000_000, ms: 1300 })
    }
    fn disks(&self) -> Vec<Disk> {
        vec![Disk { path: "/dev/nvme0n1".into(), bytes: 256_060_514_304, model: "Samsung SSD 980".into() }, Disk { path: "/dev/sda".into(), bytes: 1_000_204_886_016, model: "WDC WD10EZEX".into() }]
    }
    fn start_install(&self, _: &str, _: &str, _: &phai_admin::Person) -> Result<(), String> {
        Ok(())
    }
    fn install_progress(&self) -> Option<Progress> {
        std::env::var("PREVIEW_PROGRESS").ok().map(|_| Progress { step: 7, steps: 17, finished: None })
    }
    fn power(&self, _: Power) -> Result<(), String> {
        Ok(())
    }
    /// A made-up authority (any DER does for the page): the certificate's button, its fingerprint and steps.
    fn ca(&self) -> Option<Vec<u8>> {
        Some(b"\x30\x82\x01\x0a phai-office preview authority".to_vec())
    }
    /// As an installed machine with HTTPS: the status page's address and QR say https://.
    fn https(&self) -> bool {
        !self.cd
    }
    fn packages(&self) -> String {
        "busybox-1.37.0-r30 x86_64 {busybox} (GPL-2.0-only) [installed]\nmusl-1.2.5-r21 x86_64 {musl} (MIT) [installed]\nopenssh-10.3_p1-r2 x86_64 {openssh} (SSH-OpenSSH) [installed]\n".into()
    }
    fn random(&self) -> [u8; 16] {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        t.to_le_bytes()
    }
    /// SSH off and no key; `PREVIEW_CODE_KEPT=1` skips ตั้งรหัส 6 หลัก to see the pages behind it (code: any app with the
    /// secret 20 zero bytes).
    fn ssh(&self, _cmd: &str, _login: &str, _args: Vec<(String, phai_json::Value)>) -> Result<phai_json::Value, String> {
        phai_json::parse(r#"{"on":false,"password":false,"host":"","keys":[],"max":16,"drives":[]}"#).map_err(|e| format!("{e:?}"))
    }
    fn two_step(&self, _login: &str) -> Option<(Vec<u8>, Option<u64>)> {
        std::env::var("PREVIEW_CODE_KEPT").ok().map(|_| (vec![0; 20], None))
    }
    fn two_step_keep(&self, _login: &str, _kept: Option<(&[u8], u64)>) -> Result<(), String> {
        Ok(())
    }
    /// `PREVIEW_ADMIN=1`: an installed machine's sign-in; any name and password go on to ตั้งรหัส 6 หลัก.
    fn admins(&self) -> Vec<(String, String)> {
        if std::env::var("PREVIEW_ADMIN").is_ok() { vec![("preview".into(), "preview".into())] } else { Vec::new() }
    }
    fn sign_in(&self, login: &str, _password: &str) -> Result<phai_admin::Signed, phai_admin::Refused> {
        Ok(phai_admin::Signed { login: login.into(), display: login.into(), admin: true })
    }
    fn pause(&self, _: Duration) {}
    fn log(&self, line: &str) {
        eprintln!("{line}");
    }
}

fn main() {
    let admin = Admin::new(Fake { cd: std::env::var("PREVIEW_CD").is_ok() }, "123456".into());
    let l = std::net::TcpListener::bind("127.0.0.1:8099").expect("port 8099");
    eprintln!("preview: http://127.0.0.1:8099/phai/ (PIN 123456)");
    for s in l.incoming().flatten() {
        let mut r = BufReader::new(s.try_clone().expect("clone"));
        let mut w = s;
        if let Ok(Some(req)) = phai_http::read_request(&mut r, &phai_http::Limits::default()) {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let _ = admin.handle(&req, now).write_to(&mut w, now, req.method == "HEAD");
        }
    }
}
