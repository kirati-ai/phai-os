# vendor/: what Phai OS builds with from Phai's other repositories

ระบบปฏิบัติการไผ่ใช้ crate ของโครงการไผ่อื่น (สตูดิโอไผ่, ภาษาไผ่ · PHS, ฐานข้อมูลไผ่) โฟลเดอร์นี้เก็บสำเนาของมันไว้
เพื่อให้คนที่ clone หรือ fork phai-os ไปอย่างเดียว compile ได้ โดยไม่ต้องมีที่เก็บอื่นอยู่ข้างๆ

Phai OS compiles in crates of Phai's other projects. This folder holds a copy of each, so a clone or fork of
phai-os alone builds, with no other repository fetched:

```
git clone https://github.com/kirati-ai/phai-os && cd phai-os
sh tools/fork-setup.sh      # puts vendor/phai-studio, vendor/phai-phs, vendor/phai-sql beside phai-os
cargo build
```

Phai OS's manifests read these crates where they live on Phai's own machines, beside phai-os
(`../phai-studio/crates/phai-ui`), not inside vendor/: phai-phs, phai-studio, phai-browser, phai-desk and phai-office
read phai-os's crates by path, and one build must hold one phai-gzip, not one from vendor/ and one from
../phai-studio (cargo refuses two: "package collision in the lockfile"). Cargo's `[patch]` cannot replace a path
dependency, so the sister folder is the one layout that keeps one copy per build in every repository with none of
them changed. `tools/fork-setup.sh` never touches a real checkout already there.

| Folder | Copied from | What |
|---|---|---|
| `phai-studio/crates/*` | phai-studio | phai-ui, phai-surface, phai-theme, phai-icon, phai-image, phai-gzip, phai-av1, phai-hevc, phai-chart, phai-counter, phai-data, phai-gpu, phai-webview (and `crates/phai-3d/src/scene.wgsl`, which phai-gpu reads) |
| `phai-phs/crates/*` | phai-phs | phs, phs-form, phs-db, phs-keep, phai-alloc (the overview page `server/sites/phai-admin`) |
| `phai-sql` | phai-sql | the crate phai-sql (its `Cargo.toml`, `src`, licences; its tests and docs stay at home) |
| `SOURCES` | | each crate's repository, commit and licence |
| `CRATES-IO.txt` | | the crates.io crates Phai OS's programs compile in, each with its licence |

**Never edit here.** The mother repository is the source of truth (Phai Studio is the eldest): change it there,
commit, then in phai-os run `sh tools/vendor-sync.sh` and commit `vendor/`. `sh tools/vendor-sync.sh --check`
exits 1 when this folder is not what the mother repositories hold, or when a manifest reaches a crate that a
fork would not have; the test `crates/phai/tests/vendor_in_step.rs` runs it whenever the mother repositories are beside phai-os
(a fork without them skips it).

The copies are whole crates as `git archive HEAD` gives them (no `target/`, nothing uncommitted), in their
mother's layout. Their `Cargo.toml` is made to stand alone: values taken from the mother's workspace
(`version.workspace = true`, `windows = { workspace = true }`) are written out; their paths stay the mother's
(`../../../phai-os/crates/phai-http` reaches phai-os once the copy stands at ../phai-studio). The root `Cargo.toml`
excludes `vendor`, so nothing here is ever taken for a member of Phai OS's workspace.

## Licences

Phai Studio's and Phai SQL's crates here are under "Phai License 1.1 or GPL-2.0-or-later" at the receiver's choice, PHS's
under GPL-2.0-or-later with the PHS Runtime Exception (`phai-phs/LICENSES/PHS-runtime-exception.txt`; each repository's NOTICE);
inside Phai OS they are taken under Phai OS's own licence (`LICENSE`, `NOTICE`). The crates from crates.io
keep their own licences (`CRATES-IO.txt`: MIT, Apache-2.0, BSD and the like); they are not copied here: cargo
fetches them from crates.io (about 360 MB unpacked, the `windows` crate alone 115 MB, too much to carry in git).
