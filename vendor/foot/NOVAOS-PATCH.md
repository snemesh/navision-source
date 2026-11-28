# foot 1.25.0, patched for NovaOS

This folder is [foot](https://codeberg.org/dnkl/foot) 1.25.0 (tag `1.25.0`,
MIT, `LICENSE`), with two changes. `scripts/build-foot` builds it with meson
into `target/foot` and puts the program in `target/release/nova-foot`;
`scripts/promote` runs it and `scripts/install-base` takes `nova-foot` into
the release. `scripts/nova-term` runs it, or the system's foot when it was
not built. The first commit of this folder is foot as released: `git diff`
against it shows the patch.

## What and why

**The link under the pointer is underlined, and a click opens it**
(`link-hover.c`, `link-hover.h`), as in iTerm2, Kitty and WezTerm. foot
itself has no such thing: links show and open only in URL mode
(Ctrl+Shift+O, labels), and OSC-8 links are "not clickable" (`man
foot.ini`, `osc8-underline`). NovaOS's user wants links quiet until the
pointer is on one (docs/TERMINAL-LINKS.md).

- When the pointer moves to another cell with no button held, the links of
  the view are collected as URL mode collects them (`urls_collect()`:
  OSC-8 links and the `[url] regex`), and the one under the pointer is
  remembered. Its cells are drawn again with the URL underline
  (`render.c`, `render_cell()`), and the pointer becomes a hand
  (`CURSOR_SHAPE_POINTER`, `terminal.c`, `cursor-shape.[ch]`). Nothing is
  looked for while the pointer rests; staying on the same link looks for
  nothing either.
- A left press on that link and a release on it without having dragged
  opens it with `[url] launch` (`urls_open()` in `url-mode.c`, which URL
  mode's own `activate_url()` serves) — after the double-click time
  (300 ms, the window `input.c` counts clicks with) has passed with no
  second press, so a double click still selects the word and a drag still
  selects text. The wait is a one-shot timerfd armed only by such a click.
- Not while the application has the mouse (mouse reporting, unless Shift
  is held, as for selection), in URL mode or in search. A key press, the
  pointer leaving and a scroll update or drop the underline.

Where foot is touched besides the new file: `input.c` (motion, button,
leave, scroll and key hooks, each marked `NovaOS`), `render.c` (one
condition), `terminal.[ch]` (the state, its timer freed with the terminal,
the hand pointer), `url-mode.[ch]` (`urls_open()`), `cursor-shape.[ch]`
(the hand), `meson.build` (the new file).

**Another scale keeps the window's size** (`wayland.c`,
`update_term_for_output_change()`). foot keeps the text grid when the
output's scale changes or the window goes to a monitor with another one,
so the window's logical size followed the cells' rounding at each scale:
1135 → 1149 → 1159 → 1208 logical pixels at 200/250/300/100 %, past the
screen's right edge after the compositor had fitted it (#1615). As in
macOS and GNOME, the window keeps its size and the number of columns
changes. The font size keys (Ctrl+= and Ctrl+-) still keep the grid
(`resize-keep-grid`).

## Building

Warnings are not errors (`-Dwerror=false`, as in Debian's package): with
glibc 2.42's const-correct `memchr`/`strchr` foot 1.25 warns. No docs,
terminfo or themes (the system's foot package has them). No PGO: the
system's foot is built with it, ours is not yet.
