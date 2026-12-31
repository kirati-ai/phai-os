//! phai-os.monrak.net: what every page sees.

use phs::prelude::*;

/// Alpha 1.5.6 and its four discs (alpha.rs, discs.txt).
pub mod alpha;

/// The site's name, in the layout's <title>.
pub fn site_name() -> &'static str {
    t("ระบบปฏิบัติการไผ่ · Phai OS")
}

/// PHS's own policy for a page, with one thing more: WebAssembly may be compiled ('wasm-unsafe-eval'), so
/// the lab can run Phai OS's Rust (public/phai.wasm). It lets no script run that was not already allowed:
/// scripts stay this site's files or carry this answer's nonce.
pub fn allow_wasm(req: &Request) {
    req.set_header(
        "Content-Security-Policy",
        &format!(
            "default-src 'self'; script-src 'self' 'nonce-{}' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
             img-src 'self' data: blob:; font-src 'self' data:; object-src 'none'; base-uri 'self'; \
             form-action 'self' https:; frame-ancestors 'self'",
            req.nonce()
        ),
    );
}
