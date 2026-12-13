//! `phai-vpn`: Phai's office VPN daemon and management CLI (`docs/vpn.md`).
//!
//!   phai-vpn serve [--conf FILE] [--interface NAME]
//!   phai-vpn connect CLIENT_CONF [--interface NAME]
//!   phai-vpn login [--gate HOST:PORT] [--ca FILE] [--user LOGIN] [--totp CODE]   (reads PHAI_VPN_PASSWORD)
//!   phai-vpn logout [--gate HOST:PORT] [--ca FILE]
//!   phai-vpn add-device --user LOGIN --name DEVICE [--auth MODE] [--conf FILE] [--out-client FILE] [--lan CIDR]
//!   phai-vpn totp --user LOGIN [--file FILE] [--now]
//!   phai-vpn keygen [--pub]
//!   phai-vpn check [FILE]
//!   phai-vpn status [--json]

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn usage() -> &'static str {
    "usage:\n  \
       phai-vpn serve [--conf /etc/phai/vpn.conf] [--interface phai-vpn0]\n  \
       phai-vpn connect CLIENT_CONF [--interface phai-vpn0]\n  \
       phai-vpn login [--gate 10.99.0.1:8443] [--ca FILE] [--user LOGIN] [--totp CODE]  (env PHAI_VPN_PASSWORD)\n  \
       phai-vpn logout [--gate 10.99.0.1:8443] [--ca FILE]\n  \
       phai-vpn add-device --user LOGIN --name DEVICE [--auth password|password+totp|key-only] [--conf FILE] [--out-client FILE] [--lan CIDR]\n  \
       phai-vpn totp --user LOGIN [--file /etc/phai/vpn/totp.json] [--now]\n  \
       phai-vpn keygen [--pub]\n  \
       phai-vpn check [FILE]\n  \
       phai-vpn status [--json]"
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        Some("serve") => cmd_serve(&args[1..]),
        Some("connect") => cmd_connect(&args[1..]),
        Some("login") => cmd_gate(&args[1..], false),
        Some("logout") => cmd_gate(&args[1..], true),
        Some("add-device") => cmd_add_device(&args[1..]),
        Some("totp") => cmd_totp(&args[1..]),
        Some("keygen") => cmd_keygen(&args[1..]),
        Some("check") => cmd_check(&args[1..]),
        Some("status") => cmd_status(&args[1..]),
        Some("--version") => {
            println!("phai-vpn {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("{}", usage());
            return ExitCode::from(2);
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-vpn: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let path = args.first().map(String::as_str).unwrap_or("/etc/phai/vpn.conf");
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let cfg = phai_vpn::conf::VpnConfig::parse(&text).map_err(|e| format!("{path}: {e}"))?;
    println!(
        "ok: port={} subnet={} reach={} auth={} devices={}",
        cfg.port,
        cfg.subnet,
        cfg.reach.as_str(),
        cfg.auth.as_str(),
        cfg.devices.len()
    );
    Ok(())
}

fn cmd_status(args: &[String]) -> Result<(), String> {
    let json = args.first().map(String::as_str) == Some("--json");
    let path = if json { "/run/phai-vpn/peers.json" } else { "/run/phai-vpn/status" };
    let text = std::fs::read_to_string(path)
        .map_err(|_| "phai-vpn is not running (/run/phai-vpn/status not found)".to_string())?;
    print!("{text}");
    if json && !text.ends_with('\n') {
        println!();
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn cmd_serve(_: &[String]) -> Result<(), String> {
    Err("phai-vpn serve runs on Linux".into())
}

#[cfg(target_os = "linux")]
fn cmd_serve(args: &[String]) -> Result<(), String> {
    let mut conf = phai_vpn::linux::DEFAULT_CONF.to_string();
    let mut iface = "phai-vpn0".to_string();
    let mut i = 0;
    while i < args.len() {
        let next = || args.get(i + 1).cloned().ok_or_else(|| format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--conf" => conf = next()?,
            "--interface" => iface = next()?,
            other => return Err(format!("unknown option {other}")),
        }
        i += 2;
    }
    phai_vpn::linux::serve(&conf, &iface)
}

#[cfg(not(target_os = "linux"))]
fn cmd_connect(_: &[String]) -> Result<(), String> {
    Err("phai-vpn connect runs on Linux".into())
}

#[cfg(target_os = "linux")]
fn cmd_connect(args: &[String]) -> Result<(), String> {
    let Some(conf) = args.first() else {
        return Err("connect needs CLIENT_CONF".into());
    };
    let mut iface = "phai-vpn0".to_string();
    let mut i = 1;
    while i < args.len() {
        let next = || args.get(i + 1).cloned().ok_or_else(|| format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--interface" => iface = next()?,
            other => return Err(format!("unknown option {other}")),
        }
        i += 2;
    }
    phai_vpn::linux::connect(conf, &iface)
}

#[cfg(not(target_os = "linux"))]
fn cmd_gate(_: &[String], _: bool) -> Result<(), String> {
    Err("phai-vpn login/logout runs on Linux".into())
}

#[cfg(target_os = "linux")]
fn cmd_gate(args: &[String], logout: bool) -> Result<(), String> {
    let mut gate = format!("10.99.0.1:{}", phai_vpn::GATE_PORT);
    let mut ca: Option<String> = None;
    let mut user: Option<String> = None;
    let mut totp: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let next = || args.get(i + 1).cloned().ok_or_else(|| format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--gate" => gate = next()?,
            "--ca" => ca = Some(next()?),
            "--user" => user = Some(next()?),
            "--totp" => totp = Some(next()?),
            other => return Err(format!("unknown option {other}")),
        }
        i += 2;
    }
    phai_vpn::linux::gate_cli(&gate, ca.as_deref(), logout, user.as_deref(), totp.as_deref())
}

#[cfg(not(target_os = "linux"))]
fn cmd_keygen(args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("--pub") {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string())?;
        let priv_key = phai_vpn::conf::decode_key(s.trim()).ok_or("invalid base64 private key")?;
        println!("{}", phai_vpn::conf::encode_key(&phai_crypto::x25519::public(&priv_key)));
        return Ok(());
    }
    Err("phai-vpn keygen runs on Linux (/dev/urandom)".into())
}

#[cfg(target_os = "linux")]
fn cmd_keygen(args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("--pub") {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map_err(|e| e.to_string())?;
        let mut priv_key =
            phai_vpn::conf::decode_key(s.trim()).ok_or("invalid base64 private key")?;
        let pub_key = phai_crypto::x25519::public(&priv_key);
        priv_key.fill(0);
        println!("{}", phai_vpn::conf::encode_key(&pub_key));
        return Ok(());
    }
    let mut priv_key = phai_vpn::linux::os_random_32()?;
    let pub_key = phai_crypto::x25519::public(&priv_key);
    println!("private-key = {}", phai_vpn::conf::encode_key(&priv_key));
    println!("public-key = {}", phai_vpn::conf::encode_key(&pub_key));
    priv_key.fill(0);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn cmd_add_device(_: &[String]) -> Result<(), String> {
    Err("phai-vpn add-device runs on Linux".into())
}

#[cfg(target_os = "linux")]
fn cmd_add_device(args: &[String]) -> Result<(), String> {
    use phai_vpn::conf::{AuthMode, DeviceConfig, Ipv4Net, VpnConfig};
    use phai_vpn::rtnetlink::parse_proc_net_route;

    let mut conf_path = phai_vpn::linux::DEFAULT_CONF.to_string();
    let mut user: Option<String> = None;
    let mut name: Option<String> = None;
    let mut auth: Option<AuthMode> = None;
    let mut out_client: Option<String> = None;
    let mut lan: Option<Ipv4Net> = None;
    let mut full_tunnel = false;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--full-tunnel" {
            full_tunnel = true;
            i += 1;
            continue;
        }
        let next = || args.get(i + 1).cloned().ok_or_else(|| format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--conf" => conf_path = next()?,
            "--user" => user = Some(next()?),
            "--name" => name = Some(next()?),
            "--auth" => {
                let v = next()?;
                auth = Some(AuthMode::parse(&v).ok_or_else(|| format!("unknown --auth {v}"))?);
            }
            "--out-client" => out_client = Some(next()?),
            "--lan" => {
                let v = next()?;
                lan = Some(Ipv4Net::parse(&v).ok_or_else(|| format!("invalid CIDR {v}"))?);
            }
            other => return Err(format!("unknown option {other}")),
        }
        i += 2;
    }

    let user = user.ok_or("--user LOGIN is required")?;
    let name = name.ok_or("--name DEVICE is required")?;
    let existing = std::fs::read_to_string(&conf_path).unwrap_or_default();
    let mut cfg = VpnConfig::parse(&existing).map_err(|e| format!("{conf_path}: {e}"))?;

    let (_, server_pub) = phai_vpn::linux::load_or_create_server_key(None)?;
    let ip = cfg.next_free_ip().ok_or("no free IP left in VPN subnet")?;
    let mut client_priv = phai_vpn::linux::os_random_32()?;
    let client_pub = phai_crypto::x25519::public(&client_priv);
    let psk = phai_vpn::linux::os_random_32()?;

    let dev = DeviceConfig {
        name,
        user,
        public_key: client_pub,
        psk,
        ip,
        lan,
        auth,
        created: String::new(),
    };
    cfg.devices.push(dev.clone());
    // Validate the resulting config as a whole before writing anything!
    let new_conf_text = cfg.to_text();
    VpnConfig::parse(&new_conf_text).map_err(|e| e.to_string())?;

    let office_lans = parse_proc_net_route(
        &std::fs::read_to_string("/proc/net/route").unwrap_or_default(),
    );
    let client_text = cfg.client_wireguard_conf(
        &dev,
        &client_priv,
        &server_pub,
        &office_lans,
        full_tunnel,
        true,
    );
    // Wipe client private key immediately (`docs/vpn.md`: Server never retains private keys!)
    client_priv.fill(0);

    if let Some(parent) = std::path::Path::new(&conf_path).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&conf_path, new_conf_text).map_err(|e| format!("{conf_path}: {e}"))?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&conf_path, std::fs::Permissions::from_mode(0o640));
    }

    if let Some(client_file) = out_client {
        std::fs::write(&client_file, &client_text).map_err(|e| format!("{client_file}: {e}"))?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&client_file, std::fs::Permissions::from_mode(0o600));
        println!("added {} ({}) -> {}", dev.name, phai_vpn::conf::format_ipv4(dev.ip), client_file);
    } else {
        print!("{client_text}");
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn cmd_totp(_: &[String]) -> Result<(), String> {
    Err("phai-vpn totp runs on Linux".into())
}

#[cfg(target_os = "linux")]
fn cmd_totp(args: &[String]) -> Result<(), String> {
    use phai_vpn::gate::{TotpEntry, TotpStore};
    use phai_vpn::totp::{otpauth_uri, totp_at};
    use std::time::{SystemTime, UNIX_EPOCH};

    let mut file = phai_vpn::linux::TOTP_PATH.to_string();
    let mut user: Option<String> = None;
    let mut print_now = false;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--now" {
            print_now = true;
            i += 1;
            continue;
        }
        let next = || args.get(i + 1).cloned().ok_or_else(|| format!("{} needs a value", args[i]));
        match args[i].as_str() {
            "--user" => user = Some(next()?),
            "--file" => file = next()?,
            other => return Err(format!("unknown option {other}")),
        }
        i += 2;
    }
    let user = user.ok_or("--user LOGIN is required")?;
    let mut store = TotpStore::parse(&std::fs::read_to_string(&file).unwrap_or_default());
    let secret = if let Some(existing) = store.entries.get(&user) {
        existing.secret.clone()
    } else {
        let rnd = phai_vpn::linux::os_random_32()?;
        let sec = rnd[..20].to_vec(); // 160-bit TOTP secret (RFC 6238 recommends >= 128-bit)
        store.entries.insert(user.clone(), TotpEntry { secret: sec.clone(), last_step: None });
        if let Some(parent) = std::path::Path::new(&file).parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, store.to_json()).map_err(|e| format!("{file}: {e}"))?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640));
        sec
    };
    println!("{}", otpauth_uri("Phai VPN", &user, &secret));
    if print_now {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        println!("code = {:06}", totp_at(&secret, secs));
    }
    Ok(())
}
