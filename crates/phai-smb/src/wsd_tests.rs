use super::*;

fn me() -> Device {
    Device { address: urn(&[0x6a, 0x1f, 0x2b, 0x3c, 0x4d, 0x5e, 0x40, 0x71, 0x82, 0x93, 0xa4, 0xb5, 0xc6, 0xd7, 0xe8, 0xf9]), name: "phai-server".into(), workgroup: "WORKGROUP".into(), version: "0.1.0".into(), instance: 1_796_000_000 }
}

/// A Probe as Function Discovery sends it: its own prefixes, the types it looks for declared on
/// the Probe element itself.
fn probe(types: &str, scopes: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery">
 <soap:Header>
  <wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To>
  <wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action>
  <wsa:MessageID>urn:uuid:0a6dc791-2be6-4991-9af1-454778a1917a</wsa:MessageID>
 </soap:Header>
 <soap:Body>
  <wsd:Probe xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof" xmlns:p="http://example.com/printers">
   <wsd:Types>{types}</wsd:Types>{scopes}
  </wsd:Probe>
 </soap:Body>
</soap:Envelope>"#
    )
}

#[test]
fn a_probe_for_devices_is_answered() {
    let id = "urn:uuid:0a6dc791-2be6-4991-9af1-454778a1917a".to_string();
    assert_eq!(asked(&probe("wsdp:Device", ""), &me()), Some(Asked::Probe(id.clone())));
    // no type named: every device matches
    assert_eq!(asked(&probe("", ""), &me()), Some(Asked::Probe(id.clone())));
    // another kind of device, a type whose prefix is not declared, scopes this machine lacks: silent
    assert_eq!(asked(&probe("p:Printer", ""), &me()), None);
    assert_eq!(asked(&probe("wsdp:Device p:Printer", ""), &me()), None);
    assert_eq!(asked(&probe("x:Device", ""), &me()), None);
    assert_eq!(asked(&probe("wsdp:Device", "<wsd:Scopes>ldap:///ou=x</wsd:Scopes>"), &me()), None);
    // other prefixes for the same namespaces, the type in the default namespace, entities in the ID
    let other = probe("Device", "")
        .replace("soap:", "s:")
        .replace("xmlns:soap", "xmlns:s")
        .replace("wsa:", "a:")
        .replace("xmlns:wsa", "xmlns:a")
        .replace("xmlns:wsdp=", "xmlns=")
        .replace("urn:uuid:0a6dc791", "urn:uuid:&#x30;a6dc791");
    assert_eq!(asked(&other, &me()), Some(Asked::Probe(id)));
}

#[test]
fn a_resolve_for_this_machine_only() {
    let resolve = |addr: &str| {
        format!(
            r#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:a="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery"><s:Header><a:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Resolve</a:Action><a:MessageID>urn:uuid:1</a:MessageID></s:Header><s:Body><d:Resolve><a:EndpointReference><a:Address>{addr}</a:Address></a:EndpointReference></d:Resolve></s:Body></s:Envelope>"#
        )
    };
    assert_eq!(asked(&resolve(&me().address.to_uppercase().replace("URN:UUID:", "urn:uuid:")), &me()), Some(Asked::Resolve("urn:uuid:1".into())));
    assert_eq!(asked(&resolve("urn:uuid:00000000-0000-0000-0000-000000000000"), &me()), None);
}

#[test]
fn what_this_machine_says_reads_back() {
    let m = me();
    let x = xaddrs(&m, &[std::net::Ipv4Addr::new(10, 9, 0, 1).into()]);
    assert_eq!(x, "http://10.9.0.1:5357/6a1f2b3c-4d5e-4071-8293-a4b5c6d7e8f9");
    // a link with IPv4 and IPv6: every address, IPv6 in brackets with no zone
    let ll: std::net::Ipv6Addr = "fe80::a00:27ff:fe4e:66a1".parse().unwrap();
    let both = xaddrs(&m, &[std::net::Ipv4Addr::new(10, 9, 0, 1).into(), "fd00::a".parse::<std::net::Ipv6Addr>().unwrap().into(), ll.into()]);
    assert_eq!(both, "http://10.9.0.1:5357/6a1f2b3c-4d5e-4071-8293-a4b5c6d7e8f9 http://[fd00::a]:5357/6a1f2b3c-4d5e-4071-8293-a4b5c6d7e8f9 http://[fe80::a00:27ff:fe4e:66a1]:5357/6a1f2b3c-4d5e-4071-8293-a4b5c6d7e8f9");
    let (els, ns) = elements(&probe_matches(&m, 1, "urn:uuid:2", "urn:uuid:9", &both)).unwrap();
    assert_eq!(text_of(&els, &ns, WSD, "XAddrs"), Some(both.as_str()));
    assert_eq!(xaddrs(&m, &[]), "", "no address: an empty list, never a broken URI");
    let h = hello(&m, 1, "urn:uuid:2", &x);
    let (els, ns) = elements(&h).unwrap();
    assert_eq!(text_of(&els, &ns, WSA, "Action"), Some("http://schemas.xmlsoap.org/ws/2005/04/discovery/Hello"));
    assert_eq!(text_of(&els, &ns, WSA, "Address"), Some("urn:uuid:6a1f2b3c-4d5e-4071-8293-a4b5c6d7e8f9"));
    assert_eq!(text_of(&els, &ns, WSD, "Types"), Some("wsdp:Device pub:Computer"));
    assert_eq!(text_of(&els, &ns, WSD, "XAddrs"), Some(x.as_str()));
    let seq = els.iter().find(|e| e.local == "AppSequence").unwrap();
    assert!(seq.attrs.contains(&("InstanceId".into(), "1796000000".into())) && seq.attrs.contains(&("MessageNumber".into(), "1".into())));
    // its own Hello heard back, a Bye: nothing to answer
    assert_eq!(asked(&h, &m), None);
    assert_eq!(asked(&bye(&m, 2, "urn:uuid:3"), &m), None);
    let p = probe_matches(&m, 3, "urn:uuid:4", "urn:uuid:probe", &x);
    let (els, ns) = elements(&p).unwrap();
    assert_eq!(text_of(&els, &ns, WSA, "RelatesTo"), Some("urn:uuid:probe"));
    assert_eq!(text_of(&els, &ns, WSA, "To"), Some(ANONYMOUS));
    assert!(els.iter().any(|e| e.local == "ProbeMatch"));
    assert!(resolve_matches(&m, 4, "urn:uuid:5", "urn:uuid:r", &x).contains("<wsd:ResolveMatch><wsa:EndpointReference>"));
}

#[test]
fn the_metadata_windows_reads() {
    let mut m = me();
    let get = format!(
        r#"<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing"><soap:Header><wsa:To>{}</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2004/09/transfer/Get</wsa:Action><wsa:MessageID>urn:uuid:get-1</wsa:MessageID><wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:Address></wsa:ReplyTo></soap:Header><soap:Body/></soap:Envelope>"#,
        m.address
    );
    assert_eq!(get_request(&get, &m), Some("urn:uuid:get-1".into()));
    assert_eq!(get_request(&get.replace("6a1f", "0000"), &m), None, "another machine's");
    assert_eq!(get_request(&get.replace("/Get<", "/Put<"), &m), None);
    // a name with what XML must escape stays text
    m.name = "a<b&c".into();
    let r = get_response(&m, "urn:uuid:6", "urn:uuid:get-1");
    let (els, ns) = elements(&r).unwrap();
    assert_eq!(text_of(&els, &ns, WSA, "Action"), Some("http://schemas.xmlsoap.org/ws/2004/09/transfer/GetResponse"));
    assert_eq!(text_of(&els, &ns, WSA, "RelatesTo"), Some("urn:uuid:get-1"));
    assert_eq!(text_of(&els, &ns, PUB, "Computer"), Some("a<b&c/Workgroup:WORKGROUP"));
    assert_eq!(text_of(&els, &ns, WSDP, "FriendlyName"), Some("เซิร์ฟเวอร์ไผ่ · Phai Server a<b&c"));
    assert_eq!(text_of(&els, &ns, WSDP, "Types"), Some("pub:Computer"));
    let dialects: Vec<&str> = els.iter().filter(|e| e.local == "MetadataSection").filter_map(|e| e.attrs.iter().find(|a| a.0 == "Dialect").map(|a| a.1.as_str())).collect();
    assert_eq!(dialects, [format!("{WSDP}/ThisDevice"), format!("{WSDP}/ThisModel"), format!("{WSDP}/Relationship")]);
}

#[test]
fn odd_input_is_not_answered_and_never_panics() {
    let m = me();
    let good = probe("wsdp:Device", "");
    // every cut of a real Probe, and every byte of it changed to a few others
    for i in 0..good.len() {
        if good.is_char_boundary(i) {
            let _ = asked(&good[..i], &m);
            let _ = get_request(&good[..i], &m);
        }
    }
    let bytes = good.as_bytes();
    for i in 0..bytes.len() {
        for b in [b'<', b'>', b'"', b'\'', b'=', b'&', b':', b' ', 0xff] {
            let mut v = bytes.to_vec();
            v[i] = b;
            if let Ok(t) = std::str::from_utf8(&v) {
                let _ = asked(t, &m);
            }
        }
    }
    for odd in ["", "<", "<>", "<a", "<!--", "<![CDATA[", "<a b=>", "<a b=\"x>", "&", "&#xFFFFFFFF;", "&#99999999999;", "<a:b:c>", "<?", "</"] {
        assert_eq!(asked(odd, &m), None, "{odd:?}");
    }
    // too big, too many elements
    assert_eq!(asked(&format!("{good}{}", " ".repeat(MAX_MESSAGE)), &m), None);
    assert_eq!(asked(&"<x>".repeat(600), &m), None);
}

#[test]
fn each_message_is_answered_once() {
    let mut s = Seen::default();
    assert!(s.first("urn:uuid:a"));
    assert!(!s.first("urn:uuid:a"), "the repeat");
    for i in 0..64 {
        s.first(&format!("urn:uuid:{i}"));
    }
    assert!(s.first("urn:uuid:a"), "forgotten after 64 others: it never grows");
    assert!(s.ids.len() <= 64);
}

#[test]
fn entities() {
    assert_eq!(unescape("a &amp; b &lt;c&gt; &quot;&apos; &#65;&#x42; &nope; & x"), "a & b <c> \"' AB &nope; & x");
    assert_eq!(escape("<a href='x'>&</a>"), "&lt;a href=&apos;x&apos;&gt;&amp;&lt;/a&gt;");
}
