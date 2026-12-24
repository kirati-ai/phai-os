//! Letters folded by Unicode's rules in the parts that take a person's name (docs/name-rules.md): only where it is no name, each
//! told here. A new one fails this test: a login is read by `phai_sys::login`; for anything else, add the line with its reason.

const ALLOWED: &[(&str, &str, &str)] = &[
    ("phai-mail-server/src/imap.rs", "hay.to_lowercase().contains", "words looked for in letters"),
    ("phai-smb/src/conn_files.rs", "to.to_string_lossy().to_lowercase()", "a file's name, as Windows compares them"),
    ("phai-smb/src/lock.rs", "path.to_string_lossy().to_lowercase()", "a file's name"),
    ("phai-smb/src/ntlm.rs", "utf16(&user.to_uppercase())", "MS-NLMP 3.3.2: the hash over the name as the client sent it"),
    ("phai-smb/src/ntlm.rs", "name.to_uppercase().chars().take(15)", "the machine's name"),
    ("phai-smb/src/ntlm.rs", "let dns = name.to_lowercase()", "the machine's name"),
    ("phai-smb/src/rpc.rs", "host.name.to_uppercase()", "the machine's name"),
    ("phai-smb/src/share.rs", "to_lowercase()", "files' names"),
];

#[test]
fn no_name_is_folded_by_a_rule_of_its_own() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let (mut looked, mut wrong) = (0, Vec::new());
    for c in ["phai-directory", "phai-install", "phai-users", "phai-admin", "phai-mail-server", "phai-smb", "phai-ssh", "phai-print", "phai-vpn", "phai-link", "phaid"] {
        for e in std::fs::read_dir(crates.join(c).join("src")).unwrap().flatten() {
            let file = format!("{c}/src/{}", e.file_name().to_string_lossy());
            if !file.ends_with(".rs") || file.contains("tests") {
                continue;
            }
            looked += 1;
            for (n, l) in std::fs::read_to_string(e.path()).unwrap().lines().enumerate() {
                let folds = ["to_lowercase()", "to_uppercase()"].iter().any(|f| l.contains(f));
                if folds && !l.trim_start().starts_with("//") && !ALLOWED.iter().any(|(f, has, _)| file == *f && l.contains(has)) {
                    wrong.push(format!("{file}:{}: {}", n + 1, l.trim()));
                }
            }
        }
    }
    assert!(looked > 60, "{looked} files");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
