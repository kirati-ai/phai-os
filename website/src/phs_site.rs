// Written by phs from this site's pages/, parts/ and layouts/: do not edit (docs/phs.md 1).
#![allow(dead_code, unused_imports, unused_variables, non_snake_case, clippy::all)]

#[path = "site.rs"]
pub mod site;
pub type Db = ();

/// Which build of the site this is (phs build writes it from what the site is made of).
pub const BUILD: phs::Build = phs::Build { id: "14de883aaa8e", at: 1798780487 };

/// What every page and `.rs` of this site sees.
pub mod prelude {
    pub use phs::prelude::*;
    pub use super::Db;
    pub use super::site::*;
    pub use super::BUILD;
}

#[path = "../parts/new157_part.rs"]
pub mod part_1_new157_part;
#[path = "../parts/programs_part.rs"]
pub mod part_2_programs_part;
#[path = "../pages/index.rs"]
pub mod page_1_index;
#[path = "../pages/index_page.rs"]
pub mod page_1_index_page;
#[path = "../pages/download_page.rs"]
pub mod page_2_download_page;
#[path = "../pages/home.rs"]
pub mod page_3_home;
#[path = "../pages/install_page.rs"]
pub mod page_4_install_page;
#[path = "../pages/kernel_page.rs"]
pub mod page_5_kernel_page;
#[path = "../pages/programs_page.rs"]
pub mod page_6_programs_page;
#[path = "../pages/v1.rs"]
pub mod page_7_v1;
#[path = "../pages/v1_page.rs"]
pub mod page_7_v1_page;

pub static ROUTES: &[phs::Route] = &[
    phs::Route { segs: &[], file: "pages/index.phs", open: false },
    phs::Route { segs: &[phs::Seg::Lit("download")], file: "pages/download.phs", open: false },
    phs::Route { segs: &[phs::Seg::Lit("home")], file: "pages/home.rs", open: false },
    phs::Route { segs: &[phs::Seg::Lit("install")], file: "pages/install.phs", open: false },
    phs::Route { segs: &[phs::Seg::Lit("kernel")], file: "pages/kernel.phs", open: false },
    phs::Route { segs: &[phs::Seg::Lit("programs")], file: "pages/programs.phs", open: false },
    phs::Route { segs: &[phs::Seg::Lit("v1")], file: "pages/v1.phs", open: false },
];

fn open_db() -> phs::Result<Db> {
    Ok(())
}

fn call(i: usize, req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match i {
        0 => page_1(req, db, ans),
        1 => page_2(req, db, ans),
        2 => page_3(req, db, ans),
        3 => page_4(req, db, ans),
        4 => page_5(req, db, ans),
        5 => page_6(req, db, ans),
        6 => page_7(req, db, ans),
        _ => Err(phs::not_found()),
    }
}

fn page_1(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { let page = page_1_index::load(req, db)?;
ans.page(200, |out| page_1_index_page::render(&page, req, out)) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET, HEAD")),
    }
}
fn page_2(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { ans.page(200, |out| page_2_download_page::render(req, out)) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET, HEAD")),
    }
}
fn page_3(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { let r = page_3_home::get(req, db)?; ans.reply(r) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET")),
    }
}
fn page_4(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { ans.page(200, |out| page_4_install_page::render(req, out)) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET, HEAD")),
    }
}
fn page_5(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { ans.page(200, |out| page_5_kernel_page::render(req, out)) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET, HEAD")),
    }
}
fn page_6(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { ans.page(200, |out| page_6_programs_page::render(req, out)) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET, HEAD")),
    }
}
fn page_7(req: &mut phs::Request, db: &Db, ans: &mut phs::Answer) -> phs::Result<()> {
    match req.method() {
        "GET" | "HEAD" => { let page = page_7_v1::load(req, db)?;
ans.page(200, |out| page_7_v1_page::render(&page, req, out)) }
        _ => ans.reply(phs::Reply::status(405).with("Allow", "GET, HEAD")),
    }
}

/// The site, for `phs::run(phs_site::SITE)`.
pub const SITE: phs::Site<Db> = phs::Site { name: "phai-os-website", routes: ROUTES, call, open_db, sign: phs::sign::Seal { scheme: 1, documents: 6, signed: 6, on: true } };
