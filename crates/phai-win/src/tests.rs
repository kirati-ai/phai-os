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

/// The shortcut Wine wrote for 7-Zip 26.06 on Phai Desktop (2026-12-05): its Name and Exec as
/// they were in the file (the Icon line is of the same form, not copied).
#[test]
fn wines_quoted_shortcuts_are_read() {
    let d = r#"[Desktop Entry]
Name=7-Zip File Manager
Exec=env "WINEPREFIX=/home/tester/.local/share/phai-win/boxes/7-zip/wine" wine "C:\\\\ProgramData\\\\Microsoft\\\\Windows\\\\Start Menu\\\\Programs\\\\7-Zip\\\\7-Zip File Manager.lnk"
Type=Application
StartupNotify=true
Icon=B5BF_7zFM.0
"#;
    let s = read_shortcut(d).unwrap();
    assert_eq!(s.name, "7-Zip File Manager");
    assert_eq!(s.prefix, "/home/tester/.local/share/phai-win/boxes/7-zip/wine");
    assert_eq!(s.target, r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\7-Zip\7-Zip File Manager.lnk");
    assert_eq!(s.icon.as_deref(), Some("B5BF_7zFM.0"));
    assert!(for_the_menu(&s.name));
    assert!(!for_the_menu("7-Zip Help") && !for_the_menu("Uninstall Notepad++"));
    // Exec's quoting (Desktop Entry Specification): escapes inside quotes, a word with a quote in it
    assert_eq!(exec_args(r#"a "b c" d\ e x="y z" "\$\"""#), ["a", "b c", "d e", "x=y z", "$\""]);
    assert_eq!(desktop_string(r"a\sb\\c"), r"a b\c");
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

/// One program cannot read another's box: the wall's list for box "7-zip" holds its own box, the
/// person's folders and the system to read, and nothing of "putty", nor the home's own files.
#[test]
fn the_wall_keeps_boxes_apart() {
    use wall::{allowed, rules, user_dirs, Access};
    let home = "/home/tester";
    let dirs = user_dirs(home, "# made by xdg-user-dirs\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOCUMENTS_DIR=\"$HOME/เอกสาร\"\nXDG_PUBLICSHARE_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/data/music\"\n");
    assert_eq!(dirs, ["/home/tester/Desktop", "/home/tester/เอกสาร", "/data/music"]);
    let boxes = "/home/tester/.local/share/phai-win/boxes";
    let r = rules(home, &format!("{boxes}/7-zip"), &dirs, Some("/run/user/1000"));
    assert_eq!(allowed(&r, &format!("{boxes}/7-zip/wine/drive_c/x.txt")), Some(Access::All));
    assert_eq!(allowed(&r, &format!("{boxes}/putty/name")), None, "another program's box");
    assert_eq!(allowed(&r, &format!("{boxes}/7-zip-2/name")), None, "a box whose name starts the same");
    assert_eq!(allowed(&r, "/home/tester/.ssh/id_ed25519"), None, "the person's own secrets");
    assert_eq!(allowed(&r, "/home/tester/.local/share/phai-win/apps/putty.app"), None);
    assert_eq!(allowed(&r, "/home/tester/เอกสาร/งบ.xlsx"), Some(Access::All));
    assert_eq!(allowed(&r, "/usr/bin/wine"), Some(Access::ReadRun));
    assert_eq!(allowed(&r, "/etc/passwd"), Some(Access::Read));
    assert_eq!(allowed(&r, "/etc/shadow"), Some(Access::Read), "the kernel's own file modes still guard it");
    assert_eq!(allowed(&r, "/root/x"), None);
    assert_eq!(allowed(&r, "/home/tester/.config/user-dirs.dirs"), Some(Access::Read));
    assert_eq!(allowed(&r, "/home/tester/.config/phai/settings"), None);
    assert_eq!(allowed(&r, "/run/user/1000/wayland-0"), Some(Access::All));
    assert!(r.iter().any(|x| x.path == format!("{boxes}/7-zip/tmp") && x.access == Access::All), "its own /tmp has a rule of its own");
}

#[test]
fn the_name_a_person_sees() {
    let putty = pe::Info { product: Some("PuTTY suite".into()), description: Some("SSH, Telnet, Rlogin, and SUPDUP client".into()), ..pe::Info::default() };
    assert_eq!(display_name("/home/t/putty.exe", Some(&putty)), "PuTTY");
    let seven = pe::Info { product: Some("7-Zip".into()), description: Some("7-Zip Installer".into()), ..pe::Info::default() };
    assert_eq!(display_name("/home/t/7z2606-x64.exe", Some(&seven)), "7-Zip");
    let only = pe::Info { description: Some("Notepad".into()), ..pe::Info::default() };
    assert_eq!(display_name("C:\\x\\np.exe", Some(&only)), "Notepad");
    assert_eq!(display_name("/home/t/tool.exe", None), "tool");
}
