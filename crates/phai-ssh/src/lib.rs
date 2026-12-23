//! `phai-ssh`: Phai's SSH server (docs/blueprint.md 2.8, ร6, in place of OpenSSH's sshd).
//!
//! - [`wire`]: SSH's data types (RFC 4251 5).
//! - [`transport`]: packets, negotiation, curve25519-sha256, keys, the AEAD ciphers (RFC 4253,
//!   RFC 8731, RFC 5647, OpenSSH's chacha20-poly1305), strict KEX.
//! - [`keys`]: the host key (OpenSSH's own file is read, so clients see the same key), user
//!   keys (ssh-ed25519; RSA with rsa-sha2-256/512; ECDSA on P-256 and P-384), key files with a
//!   passphrase (aes256-ctr, bcrypt_pbkdf).
//! - [`authorized`]: authorized_keys listed, a key checked, added, taken away (phai-keys and SSH access).
//! - [`access`]: SSH access to the machine, turned on and off by its administrator, with root's keys
//!   (แผงควบคุม › ระบบ, the Server's /phai/ pages; docs/ssh-access.md).
//! - [`auth`]: who may log in and how (RFC 4252; sshd_config's PermitRootLogin,
//!   PasswordAuthentication, AllowUsers/DenyUsers/AllowGroups/DenyGroups, MaxAuthTries and
//!   StrictModes are honoured; what Phai does not carry out says no).
//! - [`door`]: a helper let in by the owner at the screen, by a code, for an hour, with no key.
//! - [`guard`]: per-address limits: connections waiting to log in, and failed logins shut an
//!   address out for a while.
//! - [`server`] (Linux): one connection: key exchange, authentication, sessions (RFC 4254).
//! - [`sftp`] (Linux): SFTP v3, which scp uses.
//! - [`client`] (every system): the client side, a way through a server to a host and port
//!   (direct-tcpip), for Phai's programs that reach a database over SSH.
//!
//! Every cipher and signature is phai-crypto's, Phai's own from the specifications.

pub mod access;
pub mod auth;
pub mod authorized;
pub mod client;
pub mod door;
pub mod guard;
pub mod keys;
#[cfg(target_os = "linux")]
pub mod server;
#[cfg(target_os = "linux")]
pub mod sftp;
pub mod transport;
pub mod wire;

#[cfg(test)]
mod tests;
