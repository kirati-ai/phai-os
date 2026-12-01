# phai-desktop: read this first

Phai is an operating system in two editions, **Phai Desktop** (this repository) and **Phai
Server** (D:\Project.Rust\phai-server). Both are the Linux kernel on Alpine Linux, with everything
of Phai's own written in Rust. Phai Desktop is the computer for homes, schools and offices that
leave Windows: Thai first, and Phai's own display server (a Wayland compositor), desktop and
basic apps. The owner writes in Thai; answer in Thai.

**Status (2026-11-30): created only.** The owner said not to start yet. Do no stage of
docs/plan.md until they say so.

## Before any work

1. Read **HANDOFF.md's last section**: where things stand and what comes next, in order.
2. **docs/plan.md** (Thai) is the plan, stage by stage, with the questions still open for the owner.
3. **D:\Project.Rust\phai-server\CLAUDE.md**: the shared build (static musl programs from
   Windows) and how to run them on the Alpine-Phai VM.

When the owner says "ทำต่อ" ("carry on"), take the next item of HANDOFF's "Next, in this order"
and work through it without asking at each step. Write a HANDOFF section for each finished item,
and commit.

## Rules (the owner's; they always hold)

- **Commit locally. Push only when the owner says so.**
- **Ask before downloading** anything from outside (crates, toolchains, ISOs, packages, protocol
  XML files).
- **Phai's own engines are written from specifications** (Wayland's wire format and protocols,
  DRM/KMS, evdev, TrueType/OpenType), phase by phase, each with a test that checks it against the
  spec or a reference. Not wrappers around someone else's compositor or toolkit. Never copy GPL
  code into Phai's crates.
- **Claims are never made without evidence.** "Works" means run on Linux (the VM or a real
  machine), not only built on Windows.
- **Thai is drawn right or not at all**: vowels and tone marks above and below, a caret that steps
  over a whole letter, line breaks between words. A screen that cannot shape Thai is not done.
- **Text files that run on Linux use LF.** `.gitattributes` enforces it.

## Building and testing

- `cargo test --offline`: the unit tests, on Windows. The wire format is pure bytes, so it tests anywhere.
- A Linux program: `cargo build --offline --release --target x86_64-unknown-linux-musl`
  (`.cargo/config.toml` links with `rust-lld`).

## Layout

- `crates/phai-wayland`: Phai's Wayland, from the spec. Now: the wire format (`encode`, `header`,
  `decode` with a signature; `Fixed`).
- `docs/plan.md`: the plan, stage by stage.
- `docs/blueprint.md`: the heart of it, "anything" - one install brings everything (Phai's own
  system and apps, the Craft apps, Firefox, Wine), all in Thai; what is in the box, Thai, sizes.
- `docs/editions.md`: how Desktop and Server differ.
