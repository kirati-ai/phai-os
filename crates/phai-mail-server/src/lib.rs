//! `phai-mail-server`: Phai Server's mail role (อีเมลของออฟฟิศ; blueprint 7.1 decisions 50 and 55;
//! docs/mail.md). Stage ม1: mail taken in for the office's own people and groups.
//!
//! - [`addr`]: addresses as SMTP carries them (RFC 5321 4.1.2, SMTPUTF8 RFC 6531).
//! - [`book`]: who has a box: the directory's people and groups from passwd, group and shadow.
//! - [`settings`]: the settings file, `/etc/phai/mail.conf`.
//! - [`smtp`]: one connection, the receiving side (RFC 5321, 3207, 1870, 2920, 2034, 6152, 6531).
//! - [`maildir`]: the boxes on disk (Maildir), one copy for many recipients.

pub mod addr;
pub mod auth;
pub mod book;
pub mod client;
pub mod dkim;
pub mod dsn;
pub mod imap;
pub mod imapwire;
pub mod mailbox;
pub mod maildir;
pub mod mime;
pub mod outbound;
pub mod queue;
pub mod resolve;
pub mod settings;
pub mod smtp;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_imap;
#[cfg(test)]
mod tests_send;
