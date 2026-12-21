//! ภาษาไผ่ · PHS: Rust on the web the way PHP is - one `.phs` file a page, HTML with
//! `<?= ?>` and `<?phs ?>`, compiled to Rust and served by Phai's own HTTP server.
//!
//! This crate is what a site runs on: escaping by place ([`esc`]), pages sent as they are made
//! ([`Out`]), requests and replies ([`Request`], [`Reply`]), the routes ([`route`]), the files of
//! `public/` ([`files`]) and the server ([`server`]). The compiler is `phs-compile`; the spec is
//! `docs/phs.md`.

#![forbid(unsafe_code)]

/// Every request's memory is counted against its budget (`--max-memory`, crates/phai-alloc's
/// `Counted`: why it is sound is written there). musl's own allocator holds one lock for every
/// thread; a site built for musl counts in front of Phai's, which keeps small blocks in shards.
/// Elsewhere it counts in front of the system's.
#[cfg(all(target_os = "linux", target_env = "musl"))]
#[global_allocator]
static ALLOC: phai_alloc::Counted<phai_alloc::Shards> = phai_alloc::Counted(phai_alloc::Shards);
#[cfg(not(all(target_os = "linux", target_env = "musl")))]
#[global_allocator]
static ALLOC: phai_alloc::Counted<std::alloc::System> = phai_alloc::Counted(std::alloc::System);

pub mod build;
pub mod esc;
pub mod fastcgi;
pub mod files;
pub mod guard;
pub mod lang;
pub mod log;
pub mod out;
pub mod php;
pub mod request;
pub mod route;
pub mod secure;
pub mod server;
pub mod sign;
pub mod thai;
pub mod upload;
pub mod wall;
pub mod web_app;

pub use build::Build;
pub use esc::ToJson;
pub use out::{render_html, Html, IsHtml, MemoryWire, Out, Wire};
pub use request::{not_found, Body, Error, FieldError, FromField, FromForm, Login, NotFound, Reply, Request, Result};
pub use route::{Route, Seg};
pub use server::{run, run_php, serve, Answer, Config, Server, Site};
pub use thai::{baht, money, t, MoneyText, thai_date, thai_date_of, thai_date_short, thai_digits};
pub use upload::Upload;

/// What every page and its `.rs` see (docs/phs.md 4).
pub mod prelude {
    pub use crate::{baht, money, not_found, phs_put, phs_put_url, t, thai_date, thai_date_of, thai_date_short, thai_digits};
    pub use crate::{form, impl_json, FromForm, Html, Out, Reply, Request, Result, ToJson, Upload};
}
