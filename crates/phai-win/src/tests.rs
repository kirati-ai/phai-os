use super::*;

#[test]
fn box_names() {
    assert_eq!(box_id("PuTTY"), "putty");
    assert_eq!(box_id("Notepad++ 8.6"), "notepad-8-6");
    assert_eq!(box_id("โปรแกรมบัญชี"), "program");
    assert_eq!(box_id("A--B"), "a-b");
}

#[test]
fn installers_are_told_from_programs() {
    assert!(is_installer("putty-64bit-0.83-installer.msi", None));
    assert!(is_installer("Setup.exe", None));
    assert!(!is_installer("putty.exe", None));
    let i = pe::Info { description: Some("Example Setup".into()), ..pe::Info::default() };
    assert!(is_installer("x.exe", Some(&i)));
}

#[test]
fn the_app_list_round_trips() {
    let a = App { id: "putty".into(), name: "PuTTY".into(), boxed: "putty".into(), exe: "C:\\Program Files\\PuTTY\\putty.exe".into(), icon: Some("/home/t/.local/share/phai-win/boxes/putty/icon.png".into()) };
    assert_eq!(App::parse("putty", &a.to_text()), Some(a));
    assert_eq!(App::parse("x", "name=only"), None);
}

#[test]
fn wines_shortcuts_are_read() {
    let d = "[Desktop Entry]\nName=Notepad++\nExec=env WINEPREFIX=\"/home/t/.local/share/phai-win/boxes/notepad\" wine C:\\\\\\\\users\\\\\\\\Public\\\\\\\\Desktop\\\\\\\\Notepad++.lnk\nType=Application\nIcon=A8C3_notepad++.0\n";
    let s = read_shortcut(d).unwrap();
    assert_eq!(s.name, "Notepad++");
    assert_eq!(s.prefix, "/home/t/.local/share/phai-win/boxes/notepad");
    assert!(s.target.ends_with("Notepad++.lnk"), "{}", s.target);
    assert_eq!(s.icon.as_deref(), Some("A8C3_notepad++.0"));
    assert_eq!(read_shortcut("[Desktop Entry]\nName=x\nExec=firefox\n"), None);
}

/// A VS_VERSIONINFO built as the Win32 documentation lays it out, read back.
#[test]
fn version_strings_from_the_documented_layout() {
    fn block(key: &str, value: &[u8], text: bool, vlen: u16, children: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 6];
        b[2..4].copy_from_slice(&vlen.to_le_bytes());
        b[4..6].copy_from_slice(&(text as u16).to_le_bytes());
        for u in key.encode_utf16().chain([0]) {
            b.extend_from_slice(&u.to_le_bytes());
        }
        while b.len() % 4 != 0 {
            b.push(0);
        }
        b.extend_from_slice(value);
        while b.len() % 4 != 0 {
            b.push(0);
        }
        b.extend_from_slice(children);
        let len = b.len() as u16;
        b[0..2].copy_from_slice(&len.to_le_bytes());
        b
    }
    let s = |k: &str, v: &str| {
        let mut val: Vec<u8> = v.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
        let n = (val.len() / 2) as u16;
        let b = block(k, &val, true, n, &[]);
        val.clear();
        b
    };
    let table = block("040904B0", &[], true, 0, &[s("CompanyName", "Simon Tatham"), s("ProductName", "PuTTY suite"), s("FileDescription", "SSH, Telnet and Rlogin client"), s("ProductVersion", "0.83")].concat());
    let sfi = block("StringFileInfo", &[], true, 0, &table);
    let vfi = block("VarFileInfo", &[], true, 0, &block("Translation", &[9, 4, 0xb0, 4], false, 4, &[]));
    let root = block("VS_VERSION_INFO", &[0u8; 52], false, 52, &[sfi, vfi].concat());
    let v = pe::version_strings(&root);
    assert!(v.contains(&("ProductName".into(), "PuTTY suite".into())), "{v:?}");
    assert!(v.contains(&("CompanyName".into(), "Simon Tatham".into())));
    assert!(v.contains(&("ProductVersion".into(), "0.83".into())));
}

#[test]
fn a_dib_icon_with_its_mask() {
    // 2x2, 32 bits, BGRA, bottom-up; header height 4 (the mask's rows counted)
    let mut d = vec![0u8; 40];
    d[0..4].copy_from_slice(&40u32.to_le_bytes());
    d[4..8].copy_from_slice(&2u32.to_le_bytes());
    d[8..12].copy_from_slice(&4u32.to_le_bytes());
    d[14..16].copy_from_slice(&32u16.to_le_bytes());
    // bottom row then top row
    d.extend_from_slice(&[0, 0, 255, 255, 0, 255, 0, 255]);
    d.extend_from_slice(&[255, 0, 0, 255, 0, 0, 0, 0]);
    let (w, h, rgba) = pe::dib_to_rgba(&d).unwrap();
    assert_eq!((w, h), (2, 2));
    assert_eq!(&rgba[0..4], &[0, 0, 255, 255]); // top-left: blue (from the second row in the file)
    assert_eq!(&rgba[8..12], &[255, 0, 0, 255]); // bottom-left: red
    assert!(pe::read(b"not a program").is_none());
}
