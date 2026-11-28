#pragma once

/*
 * NovaOS: the link under the pointer (vendor/foot/NOVAOS-PATCH.md).
 *
 * When the pointer rests on a link — an OSC-8 hyperlink or text the
 * [url] regex matches — that link alone is underlined and the pointer
 * becomes a hand; a left click on it (no drag, no double click) opens it
 * with [url] launch, as URL mode does. Links are looked for only when the
 * pointer moves to another cell, in the visible text; nothing runs while
 * the pointer rests.
 */

#include <stdbool.h>
#include <stdint.h>

struct seat;
struct terminal;

/* The pointer moved to another cell with no button held: find the link
 * under it. */
void link_hover_update(struct seat *seat, struct terminal *term);

/* No link is under the pointer any more (it left, a key was typed). */
void link_hover_clear(struct terminal *term);

/* The renderer: is the cell at view row `row_no`, column `col` part of
 * the link under the pointer? */
bool link_hover_covers(const struct terminal *term, int row_no, int col);

/* The left button went down / up on the grid. A press on the link under
 * the pointer and a release on it without having dragged opens the link
 * once the double-click time has passed with no second press. */
void link_hover_press(struct seat *seat, struct terminal *term, int count);
void link_hover_release(struct seat *seat, struct terminal *term, uint32_t serial);

/* The terminal goes: its timer and link are freed. */
void link_hover_destroy(struct terminal *term);
