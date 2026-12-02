// Phai's Wayland code generator (desktop/docs/plan.md stage 1): reads the protocol files in
// desktop/protocol/ (wayland.xml, xdg-shell.xml; MIT, from freedesktop.org) with phai-xml and
// writes `protocol.rs` into OUT_DIR: one table entry per interface, request, event, argument and
// enum, and a module per interface with its opcodes and enum values as constants.

use std::fmt::Write;

fn arg_type(a: &phai_xml::Element) -> String {
    let nullable = a.attr("allow-null") == Some("true");
    match a.attr("type").unwrap_or("") {
        "int" => "ArgType::Int".into(),
        "uint" => "ArgType::Uint".into(),
        "fixed" => "ArgType::Fixed".into(),
        "string" => format!("ArgType::String {{ nullable: {nullable} }}"),
        "object" => format!("ArgType::Object {{ nullable: {nullable} }}"),
        "new_id" => "ArgType::NewId".into(),
        "array" => "ArgType::Array".into(),
        "fd" => "ArgType::Fd".into(),
        other => panic!("unknown argument type {other:?} on line {}", a.line),
    }
}

fn konst(name: &str) -> String {
    let up = name.to_ascii_uppercase();
    if up.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{up}")
    } else {
        up
    }
}

fn messages(out: &mut String, list: Vec<&phai_xml::Element>) {
    out.push('&');
    out.push('[');
    for m in list {
        let since: u32 = m.attr("since").and_then(|s| s.parse().ok()).unwrap_or(1);
        let destructor = m.attr("type") == Some("destructor");
        let _ = write!(out, "MessageDesc {{ name: {:?}, since: {since}, destructor: {destructor}, args: &[", m.attr("name").unwrap_or(""));
        for a in m.all("arg") {
            let name = a.attr("name").unwrap_or("");
            let iface = a.attr("interface");
            // RFC-like rule of the spec: a new_id with no interface is sent as the interface's
            // name and version first, then the id (wl_registry.bind)
            if a.attr("type") == Some("new_id") && iface.is_none() {
                let _ = write!(out, "ArgDesc {{ name: \"interface\", ty: ArgType::String {{ nullable: false }}, interface: None }}, ArgDesc {{ name: \"version\", ty: ArgType::Uint, interface: None }}, ");
            }
            let _ = write!(out, "ArgDesc {{ name: {name:?}, ty: {}, interface: {:?} }}, ", arg_type(a), iface);
        }
        out.push_str("] }, ");
    }
    out.push(']');
}

fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/protocol");
    let mut table = String::from("pub static INTERFACES: &[Interface] = &[\n");
    let mut modules = String::new();
    // every protocol file there, in name order (wayland.xml, xdg-shell.xml and the ones from
    // wayland-protocols), so a new file is read without changing this list
    let mut files: Vec<String> = std::fs::read_dir(&dir).expect("desktop/protocol").flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".xml")).collect();
    files.sort();
    println!("cargo:rerun-if-changed={}", dir.display());
    for f in &files {
        let f = f.as_str();
        let path = dir.join(f);
        println!("cargo:rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let p = phai_xml::parse(&text).unwrap_or_else(|e| panic!("{f}: {e}"));
        for i in p.all("interface") {
            let name = i.attr("name").unwrap_or("");
            let version: u32 = i.attr("version").and_then(|v| v.parse().ok()).unwrap_or(1);
            let _ = write!(table, "    Interface {{ name: {name:?}, version: {version}, requests: ");
            messages(&mut table, i.all("request").collect());
            table.push_str(", events: ");
            messages(&mut table, i.all("event").collect());
            table.push_str(", enums: &[");
            for e in i.all("enum") {
                let _ = write!(table, "EnumDesc {{ name: {:?}, bitfield: {}, entries: &[", e.attr("name").unwrap_or(""), e.attr("bitfield") == Some("true"));
                for en in e.all("entry") {
                    let v = en.attr("value").unwrap_or("0");
                    let v = if let Some(h) = v.strip_prefix("0x") { u32::from_str_radix(h, 16).unwrap_or(0) } else { v.parse().unwrap_or(0) };
                    let _ = write!(table, "({:?}, {v}), ", en.attr("name").unwrap_or(""));
                }
                table.push_str("] }, ");
            }
            table.push_str("] },\n");
            let _ = writeln!(modules, "/// `{name}`, version {version}: its opcodes and enum values.\npub mod {name} {{\n    pub const NAME: &str = {name:?};\n    pub const VERSION: u32 = {version};");
            for (k, r) in i.all("request").enumerate() {
                let _ = writeln!(modules, "    pub const {}: u16 = {k};", konst(r.attr("name").unwrap_or("")));
            }
            let _ = writeln!(modules, "    pub mod event {{");
            for (k, r) in i.all("event").enumerate() {
                let _ = writeln!(modules, "        pub const {}: u16 = {k};", konst(r.attr("name").unwrap_or("")));
            }
            let _ = writeln!(modules, "    }}");
            for e in i.all("enum") {
                let _ = writeln!(modules, "    pub mod {} {{", e.attr("name").unwrap_or(""));
                for en in e.all("entry") {
                    let v = en.attr("value").unwrap_or("0");
                    let v = if let Some(h) = v.strip_prefix("0x") { u32::from_str_radix(h, 16).unwrap_or(0) } else { v.parse().unwrap_or(0) };
                    let _ = writeln!(modules, "        pub const {}: u32 = {v};", konst(en.attr("name").unwrap_or("")));
                }
                let _ = writeln!(modules, "    }}");
            }
            let _ = writeln!(modules, "}}");
        }
    }
    table.push_str("];\n");
    let out = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("protocol.rs");
    std::fs::write(out, table + &modules).expect("write protocol.rs");
}
