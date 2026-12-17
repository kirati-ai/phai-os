//! `phai-secret`: the system's keeper of secrets, behind one interface that names no OS.
//!
//! A program that keeps something secret on disk (Phai Browser's sign-ins and cookies, a
//! database's key) never keeps the key beside the file as it is: it asks the keeper to *seal* the
//! key, writes the sealed blob, and asks the keeper to *unseal* it at the next start. Only this
//! person, on this machine, gets it back.
//!
//! - **Windows**: DPAPI (`CryptProtectData`), bound to the person's Windows account; the label is
//!   the entropy, so one program's blob does not open under another's label. Survives restarts.
//! - **Linux** (Phai OS too): the kernel's key retention service (keyrings(7)) through the
//!   `add_key`/`keyctl` system calls, no library. A random 256-bit master key lives in the
//!   person's persistent keyring (`KEYCTL_GET_PERSISTENT`: it outlives logging out, kept for 3
//!   days unused), or their user keyring where the kernel has no persistent keyrings; readable by
//!   their own processes only. A blob is XChaCha20-Poly1305 (phai-crypto) under that key, the
//!   label its associated data. **A kernel keyring lives in memory: it does not survive a reboot**
//!   ([`survives_reboot`] says false), so what was sealed is lost then, and the program starts
//!   again (asks the person again). Keeping it across reboots needs a key from the person's login
//!   (pam) or a TPM: a later step (docs: phai-browser docs/security.md).
//! - Elsewhere: no keeper; [`available`] is false and nothing is sealed.
//!
//! Random bytes come only from the kernel (phai-sys). Nothing here logs.
//!
//! [`close_folder`] closes a folder of secrets to everyone but its owner (a Windows DACL of the
//! person and SYSTEM alone, not inherited; 0700 on Linux), and says whether it was open.

use std::io;

mod folder;
pub use folder::{close_folder, Closed};

/// One sealed blob of this crate on Linux begins with this (Windows blobs are DPAPI's own).
#[cfg(target_os = "linux")]
const LINUX_MAGIC: &[u8; 4] = b"PSK1";

/// The largest secret sealed or blob unsealed: keys and passwords, not files.
pub const MAX_SECRET: usize = 64 * 1024;

/// Whether this system has a keeper (on Linux: the kernel's keyrings answer).
pub fn available() -> bool {
    imp::available()
}

/// Whether what is sealed can still be unsealed after the machine restarts (Windows: yes; Linux:
/// no, a kernel keyring is kept in memory).
pub fn survives_reboot() -> bool {
    imp::SURVIVES_REBOOT
}

/// `plain` sealed for this person on this machine, under `label` (the program's own words, such
/// as "Phai Browser profile key"). None when there is no keeper or it refused.
pub fn seal(label: &str, plain: &[u8]) -> Option<Vec<u8>> {
    if plain.len() > MAX_SECRET {
        return None;
    }
    imp::seal(label.as_bytes(), plain)
}

/// What [`seal`] sealed under the same label. None when the blob is not one, was changed, was
/// sealed under another label, for another person or machine, or (Linux) before a reboot.
pub fn unseal(label: &str, sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.is_empty() || sealed.len() > MAX_SECRET + 1024 {
        return None;
    }
    imp::unseal(label.as_bytes(), sealed)
}

/// A random 256-bit key from the kernel.
pub fn random_key() -> io::Result<[u8; 32]> {
    let mut key = [0u8; 32];
    phai_sys::random::fill(&mut key)?;
    Ok(key)
}

/// Overwrites a secret in memory before it is let go (writes the compiler must keep).
pub fn wipe(bytes: &mut [u8]) {
    phai_crypto::zeroize(bytes);
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    pub(crate) const SURVIVES_REBOOT: bool = true;

    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 1;

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            data_in: *const Blob,
            description: *const u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const Blob,
            description: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut Blob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    fn blob(bytes: &[u8]) -> Blob {
        Blob {
            len: bytes.len() as u32,
            data: bytes.as_ptr() as *mut u8,
        }
    }

    /// Copies what DPAPI gave and frees it, wiping it first when it held the plain secret.
    fn take(out: Blob, wipe: bool) -> Option<Vec<u8>> {
        if out.data.is_null() {
            return None;
        }
        // SAFETY: DPAPI answered TRUE and gave `len` bytes at `data`, allocated with LocalAlloc;
        // they are read once, then freed once with LocalFree, as its documentation asks.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(out.data, out.len as usize);
            let copy = bytes.to_vec();
            if wipe {
                super::wipe(bytes);
            }
            LocalFree(out.data.cast());
            Some(copy)
        }
    }

    pub(crate) fn available() -> bool {
        true
    }

    pub(crate) fn seal(label: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
        let (input, entropy) = (blob(plain), blob(label));
        let mut out = Blob { len: 0, data: null_mut() };
        // SAFETY: every pointer is to a live blob or null where the API allows it; no prompt is
        // shown (UI_FORBIDDEN), so this never waits on the person.
        let ok = unsafe {
            CryptProtectData(&input, null(), &entropy, null_mut(), null_mut(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return None;
        }
        take(out, false)
    }

    pub(crate) fn unseal(label: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let (input, entropy) = (blob(sealed), blob(label));
        let mut out = Blob { len: 0, data: null_mut() };
        // SAFETY: as in `seal`; the description is not asked for (null).
        let ok = unsafe {
            CryptUnprotectData(&input, null_mut(), &entropy, null_mut(), null_mut(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return None;
        }
        take(out, true)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::os::raw::c_long;

    pub(crate) const SURVIVES_REBOOT: bool = false;

    extern "C" {
        fn syscall(number: c_long, ...) -> c_long;
    }

    // add_key(2) and keyctl(2): their numbers on each architecture Phai OS runs on
    #[cfg(target_arch = "x86_64")]
    const SYS_ADD_KEY: c_long = 248;
    #[cfg(target_arch = "x86_64")]
    const SYS_KEYCTL: c_long = 250;
    #[cfg(any(target_arch = "aarch64", target_arch = "riscv64", target_arch = "loongarch64"))]
    const SYS_ADD_KEY: c_long = 217;
    #[cfg(any(target_arch = "aarch64", target_arch = "riscv64", target_arch = "loongarch64"))]
    const SYS_KEYCTL: c_long = 219;
    #[cfg(target_arch = "x86")]
    const SYS_ADD_KEY: c_long = 286;
    #[cfg(target_arch = "x86")]
    const SYS_KEYCTL: c_long = 288;
    #[cfg(target_arch = "arm")]
    const SYS_ADD_KEY: c_long = 309;
    #[cfg(target_arch = "arm")]
    const SYS_KEYCTL: c_long = 311;

    const KEY_SPEC_USER_KEYRING: c_long = -4;
    const KEYCTL_SETPERM: c_long = 5;
    const KEYCTL_SEARCH: c_long = 10;
    const KEYCTL_READ: c_long = 11;
    const KEYCTL_GET_PERSISTENT: c_long = 22;
    /// Possessor: everything; the same user: view, read, write, search, link, setattr. Nobody else.
    const PERMISSIONS: c_long = 0x3f3f_0000;

    const TYPE: &[u8] = b"user\0";
    const DESCRIPTION: &[u8] = b"phai-secret:master\0";

    /// The keyring the master key is kept in: the person's persistent keyring, else their user
    /// keyring.
    fn keyring() -> c_long {
        // SAFETY: keyctl(KEYCTL_GET_PERSISTENT, uid -1 = our own, the keyring to link it into);
        // only integers are passed.
        let r = unsafe { syscall(SYS_KEYCTL, KEYCTL_GET_PERSISTENT, -1 as c_long, KEY_SPEC_USER_KEYRING) };
        if r >= 0 { r } else { KEY_SPEC_USER_KEYRING }
    }

    fn search(ring: c_long) -> Option<c_long> {
        // SAFETY: both strings are NUL-terminated and live through the call; 0 = link nowhere.
        let r = unsafe {
            syscall(SYS_KEYCTL, KEYCTL_SEARCH, ring, TYPE.as_ptr() as c_long, DESCRIPTION.as_ptr() as c_long, 0 as c_long)
        };
        (r >= 0).then_some(r)
    }

    fn read(id: c_long) -> Option<[u8; 32]> {
        let mut buf = [0u8; 64];
        // SAFETY: the kernel writes at most `buf.len()` bytes into our buffer and answers the
        // payload's whole length.
        let r = unsafe { syscall(SYS_KEYCTL, KEYCTL_READ, id, buf.as_mut_ptr() as c_long, buf.len() as c_long) };
        let key = (r == 32).then(|| <[u8; 32]>::try_from(&buf[..32]).expect("32 bytes"));
        super::wipe(&mut buf);
        key
    }

    /// The master key, made on first use. Read from the kernel each time, never kept here.
    fn master() -> Option<[u8; 32]> {
        let ring = keyring();
        if let Some(id) = search(ring) {
            return read(id);
        }
        let mut key = super::random_key().ok()?;
        // SAFETY: the type and description are NUL-terminated, the payload is 32 live bytes.
        let id = unsafe {
            syscall(SYS_ADD_KEY, TYPE.as_ptr() as c_long, DESCRIPTION.as_ptr() as c_long, key.as_ptr() as c_long, key.len() as c_long, ring)
        };
        super::wipe(&mut key);
        if id < 0 {
            return None;
        }
        // SAFETY: integers only.
        unsafe { syscall(SYS_KEYCTL, KEYCTL_SETPERM, id, PERMISSIONS) };
        // read back: if another process made one at the same moment, the keyring's is the one
        search(ring).and_then(read)
    }

    pub(crate) fn available() -> bool {
        master().map(|mut key| super::wipe(&mut key)).is_some()
    }

    pub(crate) fn seal(label: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
        let mut key = master()?;
        let mut nonce = [0u8; 24];
        phai_sys::random::fill(&mut nonce).ok()?;
        let sealed = phai_crypto::chacha::xseal(&key, &nonce, label, plain);
        super::wipe(&mut key);
        let mut out = Vec::with_capacity(4 + 24 + sealed.len());
        out.extend_from_slice(super::LINUX_MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Some(out)
    }

    pub(crate) fn unseal(label: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < 4 + 24 + 16 || &sealed[..4] != super::LINUX_MAGIC {
            return None;
        }
        let nonce: [u8; 24] = sealed[4..28].try_into().ok()?;
        let mut key = master()?;
        let plain = phai_crypto::chacha::xopen(&key, &nonce, label, &sealed[28..]);
        super::wipe(&mut key);
        plain
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    pub(crate) const SURVIVES_REBOOT: bool = false;

    pub(crate) fn available() -> bool {
        false
    }

    pub(crate) fn seal(_label: &[u8], _plain: &[u8]) -> Option<Vec<u8>> {
        None
    }

    pub(crate) fn unseal(_label: &[u8], _sealed: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_opens_again_only_under_its_label_and_unchanged() {
        assert!(available(), "Windows and Linux have a keeper");
        let secret = random_key().unwrap();
        let sealed = seal("phai-secret test", &secret).expect("sealed");
        assert!(!sealed.windows(32).any(|w| w == secret), "the blob does not hold it plain");
        assert_eq!(unseal("phai-secret test", &sealed).as_deref(), Some(&secret[..]));
        // another label, a changed byte (anywhere), nothing, rubbish: never the secret
        assert_eq!(unseal("another program", &sealed), None);
        for at in [0, sealed.len() / 2, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert_eq!(unseal("phai-secret test", &changed), None, "byte {at}");
        }
        assert_eq!(unseal("phai-secret test", &[]), None);
        assert_eq!(unseal("phai-secret test", b"not a blob of ours"), None);
        assert_eq!(unseal("phai-secret test", &sealed[..sealed.len() - 1]), None);
    }

    #[test]
    fn two_seals_of_one_secret_differ_and_both_open() {
        let sealed1 = seal("phai-secret test", b"same").unwrap();
        let sealed2 = seal("phai-secret test", b"same").unwrap();
        assert_ne!(sealed1, sealed2, "a fresh nonce (or DPAPI's salt) each time");
        assert_eq!(unseal("phai-secret test", &sealed1).as_deref(), Some(&b"same"[..]));
        assert_eq!(unseal("phai-secret test", &sealed2).as_deref(), Some(&b"same"[..]));
    }

    #[test]
    fn too_large_is_refused_and_random_keys_differ() {
        assert_eq!(seal("t", &vec![0u8; MAX_SECRET + 1]), None);
        assert_ne!(random_key().unwrap(), random_key().unwrap());
        let mut bytes = [9u8; 16];
        wipe(&mut bytes);
        assert_eq!(bytes, [0u8; 16]);
    }

    #[test]
    fn many_threads_at_once_all_open_what_they_sealed() {
        let threads: Vec<_> = (0..8)
            .map(|i| {
                std::thread::spawn(move || {
                    for j in 0..20u8 {
                        let secret = [i as u8, j, 7];
                        let sealed = seal("phai-secret threads", &secret).unwrap();
                        assert_eq!(unseal("phai-secret threads", &sealed).as_deref(), Some(&secret[..]));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    }
}
