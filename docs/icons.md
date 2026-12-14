# Phai's icons: the file format and the first set

Phai's own specification (docs/blueprint.md 2.7, decision 14). Version 1, 2026-12-02. The code is
`phai-studio/crates/phai-icon` (in phai-os until 2026-12-04; moved so Phai Studio can show and import icons); the files are `assets/icons/` (MIT, like the code; the bamboo mark in
`assets/mark/` is reserved, blueprint 5.3).

## 1. The file: a subset of SVG Tiny 1.2

An icon is an `.svg` file using only this part of W3C's SVG Tiny 1.2. `phai-icon check` refuses a
file that uses anything else and says on which line.

| | allowed |
|---|---|
| elements | `svg`, `g`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`; comments; an `<?xml ...?>` line |
| `svg` | `xmlns="http://www.w3.org/2000/svg"`, `viewBox="0 0 24 24"` (or `0 0 16 16` for the 16 px file), `width`, `height` |
| every shape and `g` | `fill`, `stroke`, `stroke-width`, `stroke-linecap` (`round`, `butt`), `stroke-linejoin` (`round`), `fill-rule` (`nonzero`, `evenodd`), `opacity`, `transform` (`translate`, `scale`, `rotate`, `matrix`) |
| colours | `currentColor` and `none` only (the mark in `assets/mark/` may use `#rrggbb`) |
| geometry | `path d` (all of SVG's path commands, arcs too), `rect x y width height rx ry`, `circle cx cy r`, `ellipse cx cy rx ry`, `line x1 y1 x2 y2`, `polyline`/`polygon points` |

Not allowed: text, CSS (`style`, `class`), scripts, filters, gradients, patterns, images, `use`,
links, `defs`, masks and clips. Defaults are SVG's: `fill` black (here: `currentColor`), no stroke,
`stroke-width` 1. Joins are round, as the style asks (blueprint 2.7), so `miter`/`bevel` are not
part of the subset.

## 2. The drawing

- 24-unit grid, 2 units of margin, strokes 2 units wide, round ends and corners.
- The 16 px file: a 16-unit grid, 1 unit of margin, strokes 2 units on whole coordinates or 1 unit
  on half ones so every line covers whole pixels; details taken out.
- One colour (`currentColor`); a state is told by shape, never by colour alone.

## 3. The first set: the Server round (ก5)

| file | Thai name | drawn as |
|---|---|---|
| `ok` | ปกติ | a tick in a circle |
| `warning` | เตือน | an exclamation mark in a triangle |
| `error` | ผิดพลาด | a cross in an octagon |
| `disk` | ดิสก์ | a disk box with a light |
| `memory` | หน่วยความจำ | a chip with pins |
| `network` | เครือข่าย | three linked boxes |
| `clock` | นาฬิกา | a clock face |
| `install` | ติดตั้ง | an arrow down onto a tray |
| `backup` | สำรองข้อมูล | an arrow into a box |
| `restore` | กู้คืน | an arrow out of a box |
| `update` | อัปเดต | two arrows in a circle |
| `settings` | ตั้งค่า | three sliders |
| `user` | ผู้ใช้ | a person |
| `people` | หลายคน (แชร์) | two people: a folder others can see |
| `lock` | แม่กุญแจ (ดูได้อย่างเดียว) | a padlock: only to look at |
| `gear` | ฟันเฟือง (ของระบบ) | a gear: the system's, managed by the machine |
| `key` | กุญแจ (PIN) | a key |
| `office` | ออฟฟิศ | a small building |
| `power` | ปิดเครื่อง | the power sign |
| `restart` | เริ่มใหม่ | a circle arrow round a dot |
| `yes` | ตกลง | a tick |
| `cancel` | ยกเลิก | a circle with a slash |
| `close` | ปิด | a cross |
| `back` | ย้อนกลับ | an arrow to the left |
| `search` | ค้นหา | a magnifier |
| `add` | เพิ่ม | a plus |
| `delete` | ลบ | a bin |
| `edit` | แก้ไข | a pencil |
| `menu` | เมนู | three lines |
| `help` | ช่วยเหลือ | a question mark in a circle |

The mark (`assets/mark/`, the owner's choice of 2026-12-05): `bamboo.svg` (the main mark: two
culms of the same height, three flat-ended segments each with nodes not level, two leaves pointing
up; green, no background), `bamboo-16.svg` (its small form, culms thicker and nodes wider apart),
`favicon.svg` (the small form: the admin pages' favicon and home-screen icons) and
`phai-os-logo.svg` (the mark in 3D, light and shade in gradients, read as a logo, section 5:
phai-display's colour "mark" at 40 px and up).

## 4. Tests

- `phai-icon`: the checker against files that break each rule (the line is named); every file in
  `assets/` passes; every icon has its 16 px file and a Thai name.
- The drawing: each icon at 16, 24, 32 and 48 px against the same file drawn by a browser (the
  reference), and the same pixels on Windows and on Alpine.

## 5. A program's logo (added 2026-12-05)

A program's own logo (its window and installer icon, drawn large and small), a file named
`*-logo.svg`, read by phai-icon as `Kind::Logo`. Besides an icon's subset it may use:

| | allowed |
|---|---|
| colours | `#rrggbb`, and `url(#id)` naming a `linearGradient` |
| `linearGradient` | `id`, `x1 y1 x2 y2` (numbers or percentages), `gradientUnits` (`objectBoundingBox`, the default, or `userSpaceOnUse`); `stop` inside it with `offset`, `stop-color` (`#rrggbb`), `stop-opacity`. Beyond its ends the end colours go on (`pad`). |
| `defs`, `use` | `defs` holds gradients and elements with an `id`; `use href="#id"` (or `xlink:href`) draws one again, with its own `transform`, `x`, `y` and style |
| opacity | `fill-opacity`, `stroke-opacity` besides `opacity` |

As SVG says, a gradient measured on a shape's own box draws nothing on a shape with no width or
height (a straight line): such lines take `gradientUnits="userSpaceOnUse"`. The first logo is
Phai Browser's (phai-browser `assets/phai-browser-logo.svg`; its `.ico` is drawn from it).

