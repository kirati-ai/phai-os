# Scaling for fine screens (HANDOFF item 5): the plan

The owner (2026-12-05): "ฉันอยากให้ desktop font ต่างๆ ชัดเจนที่สุด และ มี หน้าต่างที่เล็กและเหมาะสม".
Their laptop is 2880×1800 at 14 inches, shown at 200 % on Windows. So Phai Desktop offers 100, 125,
150 and 200 %, and **everything is drawn at the screen's own pixels**: nothing is drawn small and
then enlarged (that blur, or 2×2 pixels, is what made Windows' QEMU window "ใหญ่เบ้อเร่อ").

## How

1. **One number, `scale`** (1.0, 1.25, 1.5, 2.0), kept in `/etc/phai/desktop.conf`. The shell and
   its hit tests keep working in logical units (today's numbers: `MENUBAR_H` 28, tiles, cards);
   the screen is `w / scale` × `h / scale` of them.
2. **`Canvas` maps logical to physical at its edges.** `fill`, `round`, `shadow`, `glass`,
   `picture`, `mask` take logical rectangles and draw on physical pixels: rounded corners and
   shadows are computed at the physical size, so they stay smooth. Rectangles snap to whole
   physical pixels (a 1-unit line is 2 pixels at 200 %, 1 at 125 %: never a half-lit line).
3. **Text at its physical size.** `text()` shapes at `size` (logical, so line breaks stay the
   same) and rasterizes each glyph at `size × scale`, placed at physical positions; the glyph cache
   is keyed by the physical size. Thai's marks above and below come from GPOS at that size, as now.
4. **Icons drawn at their physical size** from their SVG (`phai-icon` draws any size): `icon-16`
   at 200 % is drawn at 32 px, not doubled.
5. **The pointer** is in physical pixels (evdev); it is divided by `scale` before any hit test.
   The cursor set is drawn at `24 × scale`.
6. **Programs (Wayland).** `wl_output.scale` tells programs the whole part (2 at 150 % and 200 %);
   `wp_fractional_scale_v1` (with `wp_viewporter`) tells those that can the exact one. A program
   that draws at that scale is shown pixel for pixel; one that cannot is the only thing enlarged.
   Both protocols are written from their XML, as the others were (asks before downloading them).
7. **Phai's forms** (แผงควบคุม, จัดการเซิร์ฟเวอร์, phai-surface): Phai Studio must draw a form at a scale
   (`phai_surface` gets `scale` beside its size). That is a request to Studio
   (phai-studio/docs/requests.md), made when step 2 is in.
8. **The default from the screen itself**: EDID gives the screen's size in millimetres. Above about
   170 pixels per inch, 200 %; above 130, 150 %; above 110, 125 %; else 100 %.
   แผงควบคุม > ระบบ shows the choice and changes it at once.
9. **Windows small and fitting**: a program's first window is the size it asks for (xdg_toplevel's
   own size), in logical units, never stretched to the screen; Phai's own windows open at their
   form's size.

## Done when

- Pictures from `--example preview` at 2880×1800 with 200 % and 1920×1080 with 125 %: the text's
  stems are as sharp as at 100 % (no grey half-pixels from enlarging), and Thai marks sit right.
- Every hit test still lands (the menu bar's tabs, the dock, the panel, right-click menus): tests
  at each scale.
- On the VM or QEMU at 2880×1800 (virtio-gpu): foot and a GTK program are pixel for pixel at 200 %.
- A full redraw at 2880×1800 within 16 ms on four cores (shell::draw_bands).
