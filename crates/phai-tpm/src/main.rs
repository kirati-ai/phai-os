//! `phai-tpm`: looking at the machine's TPM 2.0 (console English).
//! - `phai-tpm pcrs 4,7,9`: the PCRs' SHA-256 values
//! - `phai-tpm selftest`: a secret sealed to PCRs 7 and 16, given back, then refused once PCR 16
//!   (the debug PCR, never used by a boot) is extended

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("phai-tpm: {e}");
        std::process::exit(1);
    }
}

#[cfg(target_os = "linux")]
fn run(args: &[String]) -> Result<(), String> {
    use phai_tpm::{dev::Device, Error, Tpm};
    let list = |s: &str| s.split(',').map(|p| p.trim().parse::<u32>().map_err(|_| format!("not a PCR: {p}"))).collect::<Result<Vec<u32>, String>>();
    let mut t = Tpm::new(Device::open().map_err(|e| e.to_string())?);
    match args.first().map(String::as_str) {
        Some("pcrs") => {
            let pcrs = list(args.get(1).map(String::as_str).unwrap_or("0,1,2,3,4,5,6,7,8,9"))?;
            let v = t.pcr_read(&pcrs).map_err(|e| e.to_string())?;
            for (p, d) in phai_tpm::sorted(&pcrs).iter().zip(v) {
                println!("{p:2} {}", phai_crypto::hex(&d));
            }
            Ok(())
        }
        Some("selftest") => {
            let mut secret = [0u8; 32];
            phai_sys::random::fill(&mut secret).map_err(|e| e.to_string())?;
            let t0 = std::time::Instant::now();
            let sealed = t.seal(&secret, &[7, 16]).map_err(|e| format!("seal: {e}"))?;
            println!("sealed in {} ms ({} + {} bytes)", t0.elapsed().as_millis(), sealed.private.len(), sealed.public.len());
            let t0 = std::time::Instant::now();
            let back = t.unseal(&sealed).map_err(|e| format!("unseal: {e}"))?;
            println!("unsealed in {} ms: {}", t0.elapsed().as_millis(), if back == secret { "the same secret" } else { "A DIFFERENT SECRET" });
            if back != secret {
                return Err("the secret came back different".into());
            }
            t.extend(16, &[0x5a; 32]).map_err(|e| format!("extend: {e}"))?;
            match t.unseal(&sealed) {
                Err(Error::Rc(rc)) => println!("after PCR 16 moved: refused, {}", Error::Rc(rc)),
                Err(e) => return Err(format!("after PCR 16 moved: {e}")),
                Ok(_) => return Err("after PCR 16 moved: the secret was given".into()),
            }
            let mut other = sealed.clone();
            other.srk_name[5] ^= 1;
            match t.unseal(&other) {
                Err(Error::OtherTpm) => println!("another storage key's name: refused before anything is sent"),
                r => return Err(format!("another storage key's name: {r:?}")),
            }
            Ok(())
        }
        _ => Err("usage: phai-tpm pcrs [LIST] | selftest".into()),
    }
}

#[cfg(not(target_os = "linux"))]
fn run(_: &[String]) -> Result<(), String> {
    Err("the TPM is reached on Linux only".into())
}
