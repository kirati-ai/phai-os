# Wayland protocol files

Read by `crates/phai-wayland/build.rs`, which makes Phai's tables of every interface from them.
All are MIT (each file carries its copyright and licence).

| File | From | Downloaded |
|---|---|---|
| wayland.xml | gitlab.freedesktop.org/wayland/wayland, protocol/ | 2026-12-02, with the owner's OK |
| xdg-shell.xml | wayland-protocols, stable/xdg-shell | 2026-12-02, with the owner's OK |
| viewporter.xml, linux-dmabuf-v1.xml | wayland-protocols, stable/ | 2026-12-02 night, the owner: "จัดให้หมดเลย" |
| xdg-decoration, text-input-v3, primary-selection, xdg-output, pointer-constraints, relative-pointer (unstable-v1/v3) | wayland-protocols, unstable/ | the same |
| xdg-activation-v1.xml, cursor-shape-v1.xml, fractional-scale-v1.xml | wayland-protocols, staging/ | the same |
| idle-inhibit-unstable-v1.xml | wayland-protocols, unstable/ | 2026-12-28, the owner: a film playing must not lock the screen |
| org-kde-kwin-server-decoration.xml | written by Phai: the messages GTK 3 asks for a frame with | 2026-12-19 |

The wayland-protocols files were taken from the `main` branch (raw files), not a release tarball.
