# phai-server: read this first

Phai is an operating system in two editions, **Phai Desktop** (D:\Project.Rust\phai-desktop) and
**Phai Server** (this repository). Both are the Linux kernel on Alpine Linux, with everything of
Phai's own written in Rust. Phai Server is the office server: it boots from one ISO, installs
itself with no internet, and is run from a Thai web page or a phone. The owner writes in Thai;
answer in Thai.

**Phai Suite is not this project.** Phai Suite (D:\Project.NET\phai-suite) is the bundle: a server
together with all of Phai's programs (Phai ERP, Phai Desk and the rest), installed in one go so
everything works at once. Its server today is its own Alpine + shell + PHP. Phai Server is the
server edition of Phai OS itself; lessons are read from phai-suite, which is never changed from here.

**Status (2026-11-30): stage 1 started at the owner's word.** Its blueprint is
docs/blueprint-stage1.md. Building the ISO downloads Alpine's packages and mkimage scripts on the
VM, so it waits for the owner's OK (blueprint section 10). Stage 2 onwards is not started.

## Before any work

1. Read **HANDOFF.md's last section**: where things stand and what comes next, in order.
2. **docs/plan.md** (Thai) is the plan, stage by stage, with the questions still open for the owner.
3. **D:\Project.NET\phai-suite\CLAUDE.md**, "Things learned the hard way": Alpine, mkimage, lbu,
   OpenRC, MariaDB and VirtualBox lessons that cost days. Read it before touching the ISO.

When the owner says "ทำต่อ" ("carry on"), take the next item of HANDOFF's "Next, in this order"
and work through it without asking at each step. Write a HANDOFF section for each finished item,
and commit.

## Rules (the owner's; they always hold)

- **Commit locally. Push only when the owner says so.**
- **Ask before downloading** anything from outside (crates, toolchains, ISOs, packages).
- **Phai's own parts are written from specifications**, not wrapped around someone else's
  program. Never copy GPL code into Phai's crates.
- **Claims are never made without evidence.** "Works" means run on Alpine (the VM or a real
  machine), not only built on Windows.
- **Words a person reads are Thai** (installer, admin page, status screen). **Console text is
  English**, because the Linux text console cannot draw Thai; `--th` gives Thai where a terminal
  can draw it.
- **Text files that run on Linux use LF.** `.gitattributes` enforces it.
- **Never copy `passwords.txt`** (test machines' passwords) into an ISO, a commit or a chat.

## Building and testing

- `cargo test --offline`: the unit tests, on Windows. Parsers take text, so they test anywhere.
- A Linux program, built on Windows with Rust's own linker (`.cargo/config.toml`):
  `cargo build --offline --release --target x86_64-unknown-linux-musl`
  (static, about 430 KB for `phai`).
- **Run it on Alpine** (VirtualBox VM **Alpine-Phai**, Alpine 3.24, shared with Phai Suite):
  - `"C:\Program Files\Oracle\VirtualBox\VBoxManage.exe" startvm Alpine-Phai --type headless`
  - `scp -P 2222 -i ~/.ssh/alpine-phai_ed25519 target/x86_64-unknown-linux-musl/release/phai root@127.0.0.1:/root/phai-try`
  - `ssh -i ~/.ssh/alpine-phai_ed25519 -p 2222 root@127.0.0.1 'chmod +x /root/phai-try && /root/phai-try status'`
    (`/tmp` is not executable there; use `/root`.)
  - Power it off afterwards if it was off before: `ssh ... poweroff`.

## Layout

- `crates/phai-sys`: what the machine knows about itself (memory, uptime, load, the OS's name,
  status files). Each reader is a `parse_*` on text plus `Machine::read` for the real files.
- `crates/phai`: the `phai` command (`phai status`).
- `docs/plan.md`: the plan. `docs/blueprint-stage1.md`: stage 1 (the ISO), with its tests T1-T9.
- How Phai Desktop and Phai Server differ: D:\Project.Rust\phai-desktop\docs\editions.md.
