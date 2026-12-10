//! WS-Discovery: how Windows' Network finds Phai Server's shared folders (docs/smb.md ส6).
//!
//! Written from the specifications Windows' Function Discovery speaks: WS-Discovery (April 2005,
//! namespace `http://schemas.xmlsoap.org/ws/2005/04/discovery`), SOAP-over-UDP (September 2004),
//! WS-Addressing (August 2004), and for what Windows reads afterwards over HTTP, the Devices Profile
//! for Web Services (February 2006), WS-Transfer's Get and WS-MetadataExchange's Metadata, with the
//! computer's name as [MS-PBSD] 2.2 (`pub:Computer`, "NAME/Workgroup:WORKGROUP").
//!
//! The machine says Hello when the service starts and Bye when it stops, answers a Probe for
//! `wsdp:Device` or `pub:Computer` with a ProbeMatches, a Resolve for its own address with a
//! ResolveMatches, and an HTTP Get for its metadata. Everything here is text in and text out; the
//! sockets are in `wsd_net.rs`.

/// SOAP-over-UDP's port and IPv4 group (WS-Discovery 2005/04, 2.4).
pub const PORT: u16 = 3702;
pub const GROUP: [u8; 4] = [239, 255, 255, 250];
/// Where Windows reads the metadata (the XAddrs given; 5357 is the port Windows itself uses).
pub const HTTP_PORT: u16 = 5357;
/// The longest message read (a Probe is under 1 KB; SOAP-over-UDP's datagrams under 64 KB).
pub const MAX_MESSAGE: usize = 32 * 1024;

const SOAP: &str = "http://www.w3.org/2003/05/soap-envelope";
const WSA: &str = "http://schemas.xmlsoap.org/ws/2004/08/addressing";
const WSD: &str = "http://schemas.xmlsoap.org/ws/2005/04/discovery";
const WSDP: &str = "http://schemas.xmlsoap.org/ws/2006/02/devprof";
const WSX: &str = "http://schemas.xmlsoap.org/ws/2004/09/mex";
const PUB: &str = "http://schemas.microsoft.com/windows/pub/2005/07";
const PNPX: &str = "http://schemas.microsoft.com/windows/pnpx/2005/10";
/// Where a multicast message goes, and the address of whoever asked (WS-Addressing 2004/08).
const TO_DISCOVERY: &str = "urn:schemas-xmlsoap-org:ws:2005:04:discovery";
const ANONYMOUS: &str = "http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous";
const GET: &str = "http://schemas.xmlsoap.org/ws/2004/09/transfer/Get";

/// This machine as the network sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// `urn:uuid:...`, the same every start (the SMB server's GUID).
    pub address: String,
    /// The computer's name, and its workgroup.
    pub name: String,
    pub workgroup: String,
    pub version: String,
    /// AppSequence's InstanceId: larger at each start (the start's time in seconds).
    pub instance: u64,
}

/// `urn:uuid:` and the 16 bytes as RFC 4122 3 writes them.
pub fn urn(b: &[u8; 16]) -> String {
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("urn:uuid:{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// What came in that is ours to answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// A Probe that this machine matches: its MessageID.
    Probe(String),
    /// A Resolve for this machine's address: its MessageID.
    Resolve(String),
}

/// One element: its namespace prefix and local name, its attributes, and the text right inside it.
#[derive(Debug, Clone, PartialEq)]
struct Element {
    prefix: String,
    local: String,
    attrs: Vec<(String, String)>,
    text: String,
}

/// The XML 1.0 entities and character references a SOAP message uses; anything else stays as written.
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text for XML: the five that must be escaped.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// The start tags of `xml` in order, with their text, and the namespace declarations met anywhere
/// (a prefix declared twice keeps its first). At most 512 elements: a Probe has about 15, so more is
/// not a message to answer. Comments, processing instructions and CDATA are passed over.
fn elements(xml: &str) -> Option<(Vec<Element>, Vec<(String, String)>)> {
    let mut out = Vec::new();
    let mut ns: Vec<(String, String)> = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix("!--") {
            rest = &r[r.find("-->")? + 3..];
            continue;
        }
        if let Some(r) = rest.strip_prefix("![CDATA[") {
            rest = &r[r.find("]]>")? + 3..];
            continue;
        }
        if rest.starts_with('?') || rest.starts_with('!') || rest.starts_with('/') {
            rest = &rest[rest.find('>')? + 1..];
            continue;
        }
        let end = rest.find('>')?;
        let tag = rest[..end].trim_end_matches('/');
        rest = &rest[end + 1..];
        let mut parts = tag.splitn(2, |c: char| c.is_ascii_whitespace());
        let qname = parts.next()?;
        let (prefix, local) = qname.split_once(':').unwrap_or(("", qname));
        let mut attrs = Vec::new();
        let mut a = parts.next().unwrap_or("");
        while let Some(eq) = a.find('=') {
            let name = a[..eq].trim().to_string();
            let after = a[eq + 1..].trim_start();
            let q = after.chars().next()?;
            if q != '"' && q != '\'' {
                return None;
            }
            let close = after[1..].find(q)? + 1;
            let value = unescape(&after[1..close]);
            if let Some(p) = name.strip_prefix("xmlns:") {
                if !ns.iter().any(|(x, _)| x == p) {
                    ns.push((p.to_string(), value.clone()));
                }
            } else if name == "xmlns" && !ns.iter().any(|(x, _)| x.is_empty()) {
                ns.push((String::new(), value.clone()));
            }
            attrs.push((name, value));
            a = &after[close + 1..];
        }
        let text = unescape(rest[..rest.find('<').unwrap_or(rest.len())].trim());
        out.push(Element { prefix: prefix.to_string(), local: local.to_string(), attrs, text });
        if out.len() > 512 {
            return None;
        }
    }
    Some((out, ns))
}

/// The namespace of `prefix` among the declarations.
fn namespace<'a>(ns: &'a [(String, String)], prefix: &str) -> Option<&'a str> {
    ns.iter().find(|(p, _)| p == prefix).map(|(_, n)| n.as_str())
}

/// The text of the first element named `local` in namespace `want`.
fn text_of<'a>(els: &'a [Element], ns: &[(String, String)], want: &str, local: &str) -> Option<&'a str> {
    els.iter().find(|e| e.local == local && namespace(ns, &e.prefix) == Some(want)).map(|e| e.text.as_str())
}

/// The types this machine is: a device (DPWS) that is a computer (Windows' publication).
fn ours(ns: &str, local: &str) -> bool {
    (ns == WSDP && local == "Device") || (ns == PUB && local == "Computer")
}

/// What `xml`, one datagram, asks of `me`: None for anything not ours to answer (another
/// machine's Resolve, a Probe for printers, scopes this machine has none of, our own Hello heard
/// back, broken XML).
pub fn asked(xml: &str, me: &Device) -> Option<Asked> {
    if xml.len() > MAX_MESSAGE {
        return None;
    }
    let (els, ns) = elements(xml)?;
    let action = text_of(&els, &ns, WSA, "Action")?;
    let id = text_of(&els, &ns, WSA, "MessageID").filter(|i| !i.is_empty() && i.len() <= 256)?.to_string();
    if action == format!("{WSD}/Probe") {
        // a Probe matches when every type it names is one of ours, and it names no scope
        // (WS-Discovery 2005/04 5.1: no scopes here)
        if els.iter().any(|e| e.local == "Scopes" && namespace(&ns, &e.prefix) == Some(WSD) && !e.text.is_empty()) {
            return None;
        }
        let types = text_of(&els, &ns, WSD, "Types").unwrap_or("");
        let all = types.split_ascii_whitespace().all(|q| {
            let (p, l) = q.split_once(':').unwrap_or(("", q));
            namespace(&ns, p).is_some_and(|n| ours(n, l))
        });
        return all.then_some(Asked::Probe(id));
    }
    if action == format!("{WSD}/Resolve") {
        let addr = els.iter().filter(|e| e.local == "Address" && namespace(&ns, &e.prefix) == Some(WSA)).map(|e| e.text.as_str()).next()?;
        return (addr.eq_ignore_ascii_case(&me.address)).then_some(Asked::Resolve(id));
    }
    None
}

/// The MessageID of a WS-Transfer Get for `me`'s metadata (the HTTP body Windows posts to the
/// XAddrs), or None.
pub fn get_request(xml: &str, me: &Device) -> Option<String> {
    if xml.len() > MAX_MESSAGE {
        return None;
    }
    let (els, ns) = elements(xml)?;
    if text_of(&els, &ns, WSA, "Action")? != GET {
        return None;
    }
    let to = text_of(&els, &ns, WSA, "To").unwrap_or("");
    if !to.is_empty() && !to.eq_ignore_ascii_case(&me.address) {
        return None;
    }
    text_of(&els, &ns, WSA, "MessageID").filter(|i| !i.is_empty() && i.len() <= 256).map(str::to_string)
}

fn envelope(header: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope xmlns:soap=\"{SOAP}\" xmlns:wsa=\"{WSA}\" xmlns:wsd=\"{WSD}\" xmlns:wsdp=\"{WSDP}\" xmlns:wsx=\"{WSX}\" xmlns:pub=\"{PUB}\" xmlns:pnpx=\"{PNPX}\"><soap:Header>{header}</soap:Header><soap:Body>{body}</soap:Body></soap:Envelope>"
    )
}

fn header(to: &str, action: &str, id: &str, relates: Option<&str>, seq: Option<(&Device, u64)>) -> String {
    let mut h = format!("<wsa:To>{to}</wsa:To><wsa:Action>{action}</wsa:Action><wsa:MessageID>{}</wsa:MessageID>", escape(id));
    if let Some(r) = relates {
        h += &format!("<wsa:RelatesTo>{}</wsa:RelatesTo>", escape(r));
    }
    if let Some((me, n)) = seq {
        h += &format!("<wsd:AppSequence InstanceId=\"{}\" MessageNumber=\"{n}\"/>", me.instance);
    }
    h
}

fn endpoint(me: &Device) -> String {
    format!("<wsa:EndpointReference><wsa:Address>{}</wsa:Address></wsa:EndpointReference>", escape(&me.address))
}

/// What the machine is and where to read more: in Hello, ProbeMatch and ResolveMatch.
fn match_body(me: &Device, xaddrs: &str) -> String {
    format!("{}<wsd:Types>wsdp:Device pub:Computer</wsd:Types><wsd:XAddrs>{}</wsd:XAddrs><wsd:MetadataVersion>1</wsd:MetadataVersion>", endpoint(me), escape(xaddrs))
}

/// Where Windows reads the metadata: http://IP:5357/UUID for each of `ips`, space between them
/// (XAddrs is a list of URIs, WS-Discovery 2005/04 4.1). An IPv6 address goes in brackets
/// (RFC 3986 3.2.2) without a zone: the zone is the asker's own interface, which only the asker
/// knows, and a link-local address is reached on the link the message came in on.
pub fn xaddrs(me: &Device, ips: &[std::net::IpAddr]) -> String {
    let id = me.address.trim_start_matches("urn:uuid:");
    let one = |ip: &std::net::IpAddr| match ip {
        std::net::IpAddr::V4(a) => format!("http://{a}:{HTTP_PORT}/{id}"),
        std::net::IpAddr::V6(a) => format!("http://[{a}]:{HTTP_PORT}/{id}"),
    };
    ips.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// Hello, multicast when the service starts (WS-Discovery 2005/04, 4.1).
pub fn hello(me: &Device, n: u64, id: &str, xaddrs: &str) -> String {
    envelope(&header(TO_DISCOVERY, &format!("{WSD}/Hello"), id, None, Some((me, n))), &format!("<wsd:Hello>{}</wsd:Hello>", match_body(me, xaddrs)))
}

/// Bye, multicast when it stops (4.2).
pub fn bye(me: &Device, n: u64, id: &str) -> String {
    envelope(&header(TO_DISCOVERY, &format!("{WSD}/Bye"), id, None, Some((me, n))), &format!("<wsd:Bye>{}</wsd:Bye>", endpoint(me)))
}

/// ProbeMatches, sent back to whoever probed (5.3).
pub fn probe_matches(me: &Device, n: u64, id: &str, relates: &str, xaddrs: &str) -> String {
    envelope(&header(ANONYMOUS, &format!("{WSD}/ProbeMatches"), id, Some(relates), Some((me, n))), &format!("<wsd:ProbeMatches><wsd:ProbeMatch>{}</wsd:ProbeMatch></wsd:ProbeMatches>", match_body(me, xaddrs)))
}

/// ResolveMatches, sent back to whoever resolved (6.3).
pub fn resolve_matches(me: &Device, n: u64, id: &str, relates: &str, xaddrs: &str) -> String {
    envelope(&header(ANONYMOUS, &format!("{WSD}/ResolveMatches"), id, Some(relates), Some((me, n))), &format!("<wsd:ResolveMatches><wsd:ResolveMatch>{}</wsd:ResolveMatch></wsd:ResolveMatches>", match_body(me, xaddrs)))
}

/// The answer to a Get: DPWS's ThisDevice, ThisModel and the hosted computer (the name Windows
/// shows in Network, its workgroup).
pub fn get_response(me: &Device, id: &str, relates: &str) -> String {
    let this_device = format!(
        "<wsx:MetadataSection Dialect=\"{WSDP}/ThisDevice\"><wsdp:ThisDevice><wsdp:FriendlyName>เซิร์ฟเวอร์ไผ่ · Phai Server {}</wsdp:FriendlyName><wsdp:FirmwareVersion>{}</wsdp:FirmwareVersion><wsdp:SerialNumber>1</wsdp:SerialNumber></wsdp:ThisDevice></wsx:MetadataSection>",
        escape(&me.name),
        escape(&me.version)
    );
    let this_model = format!("<wsx:MetadataSection Dialect=\"{WSDP}/ThisModel\"><wsdp:ThisModel><wsdp:Manufacturer>Phai</wsdp:Manufacturer><wsdp:ModelName>Phai Server</wsdp:ModelName><pnpx:DeviceCategory>Computers</pnpx:DeviceCategory></wsdp:ThisModel></wsx:MetadataSection>");
    let host = format!(
        "<wsx:MetadataSection Dialect=\"{WSDP}/Relationship\"><wsdp:Relationship Type=\"{WSDP}/host\"><wsdp:Host>{}<wsdp:Types>pub:Computer</wsdp:Types><wsdp:ServiceId>{}</wsdp:ServiceId><pub:Computer>{}/Workgroup:{}</pub:Computer></wsdp:Host></wsdp:Relationship></wsx:MetadataSection>",
        endpoint(me),
        escape(&me.address),
        escape(&me.name),
        escape(&me.workgroup)
    );
    envelope(&header(ANONYMOUS, &format!("{GET}Response"), id, Some(relates), None), &format!("<wsx:Metadata>{this_device}{this_model}{host}</wsx:Metadata>"))
}

/// The MessageIDs answered lately: SOAP-over-UDP sends each message twice or more, and one answer
/// is enough. Keeps the last 64, so it never grows.
#[derive(Debug, Default)]
pub struct Seen {
    ids: std::collections::VecDeque<String>,
}

impl Seen {
    /// true the first time `id` is met.
    pub fn first(&mut self, id: &str) -> bool {
        if self.ids.iter().any(|i| i == id) {
            return false;
        }
        if self.ids.len() == 64 {
            self.ids.pop_front();
        }
        self.ids.push_back(id.to_string());
        true
    }
}

#[cfg(test)]
#[path = "wsd_tests.rs"]
mod tests;
