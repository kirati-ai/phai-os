//! Inputs phai-fuzz found that once panicked the server (tests/fuzz/; the target `smb-signin`):
//! each must now be answered or end the connection, never panic.

use phai_smb::conn::{Config, Connection, Out};
use phai_smb::wire::{self, cmd, Header, HEADER};
use std::collections::HashMap;
use std::sync::Arc;

fn rng(b: &mut [u8]) {
    b.fill(7);
}

fn server() -> Connection {
    let mut users = HashMap::new();
    users.insert("somchai".to_string(), phai_smb::ntlm::nt_hash("ไผ่-2026"));
    Connection::new(Arc::new(Config { name: "phai-server".into(), guid: [0x22; 16], users, shares: vec![], access: Box::new(|_, _| phai_smb::share::Access::None), ids: Box::new(|_| None), locks: Default::default(), tries: Default::default(), encrypt: false }), rng)
}

/// The messages of a file as on TCP (MS-SMB2 2.1), each given to the server in turn.
fn replay(mut b: &[u8]) {
    let mut c = server();
    while let Some(head) = b.get(..4) {
        let Ok(n) = wire::frame_len(head.try_into().unwrap()) else { break };
        let n = n.min(b.len() - 4);
        if c.handle(&b[4..4 + n]) == Out::Close {
            break;
        }
        b = &b[4 + n..];
    }
}

#[test]
fn found_inputs_do_not_panic() {
    for name in ["compound-part-shorter-than-header-8.bin", "compound-part-shorter-than-header-32.bin", "compound-part-shorter-than-header-48.bin"] {
        let b = std::fs::read(format!("{}/tests/fuzz/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        replay(&b);
    }
}

/// A compound whose first part says the next starts 8 to 56 bytes on: that part is shorter
/// than its own header, and the connection ends (before, SESSION_SETUP read past it).
#[test]
fn a_compound_part_shorter_than_its_header_ends_the_connection() {
    for next in (8..HEADER as u32).step_by(8) {
        let mut c = server();
        let mut neg = 36u16.to_le_bytes().to_vec();
        neg.extend_from_slice(&1u16.to_le_bytes());
        neg.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0]);
        neg.extend_from_slice(&[0x11; 16]);
        neg.extend_from_slice(&[0; 8]);
        neg.extend_from_slice(&0x0202u16.to_le_bytes());
        let r = c.handle(&wire::message(&Header { command: cmd::NEGOTIATE, credits: 1, ..Header::default() }, &neg));
        assert!(matches!(r, Out::Send(_)));
        for command in [cmd::SESSION_SETUP, cmd::ECHO, cmd::CREATE] {
            let first = wire::message(&Header { command, credits: 1, message_id: 1, next_command: next, ..Header::default() }, &[25, 0]);
            let second = wire::message(&Header { command: cmd::ECHO, credits: 1, message_id: 2, ..Header::default() }, &[4, 0, 0, 0]);
            let m = [first, second].concat();
            assert_eq!(c.handle(&m), Out::Close, "NextCommand {next}, command {command}");
        }
    }
}
