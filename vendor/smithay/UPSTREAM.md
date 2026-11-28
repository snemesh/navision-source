# Smithay upstream: the first two NovaOS patches, written up to file

The two patches of 2026-10-28 only. The patches made since are described in
`NOVAOS-PATCH.md` and have no draft here.

Drafts of the issues (each could become a PR with the hunk from
`NOVAOS-PATCH.md`) for <https://github.com/Smithay/smithay>. Checked
against Smithay's `master` on 2026-10-29: both code paths are unchanged
(`build_planes`: `!state.skip || state.config.is_some()`; the damage
tracker compares `last_z_index == z_index` for every element). On master the
damage check moved into the loop that culls hidden elements, so the hunk of
`NOVAOS-PATCH.md` does not apply there as is; patches against master
`f581531d` are written (the z-index counted from the bottom element; the
cursor as an opt-in `FrameFlags::OMIT_UNCHANGED_CURSOR_PLANE`, off by
default). Not filed yet: filing posts under the owner's GitHub account, so
the owner decides.

---

## 1. DrmCompositor: an unchanged cursor plane is re-sent in every commit, which undoes legacy cursor moves

**Context.** Mutter moves the cursor plane with the legacy
`drmModeMoveCursor` ioctl between atomic commits so that the newest pointer
position reaches the next scanout (GNOME/mutter!4249). A compositor on
Smithay can do the same for frames where only the pointer moved: it draws the
cursor element where `DrmCompositor` last placed the plane, so
`try_assign_cursor_plane` finds the plane unchanged (`skip`).

**Problem.** `FrameState::build_planes` still includes every plane that has a
config (`!state.skip || state.config.is_some()`), per the comment about drivers
that mishandle partial updates without the primary plane. So each commit puts
the cursor plane back to `DrmCompositor`'s last position. With legacy moves in
between, the cursor visibly jumps back and forth and can show twice; a legacy
move issued while such a commit is queued also waits for it in the kernel (we
measured up to 12.9 ms on amdgpu).

**Proposal.** Leave a *skipped cursor plane* out of non-full commits. The
primary plane is still in every commit, so this is not the partial update the
comment warns about. Full commits (after a VT switch or a mode change) keep
sending every plane. Could be unconditional or an opt-in on `DrmCompositor`
(e.g. `set_cursor_plane_moved_externally(bool)`).

**Patch** (3 lines, `src/backend/drm/compositor/mod.rs`):
```rust
!state.skip || (state.config.is_some() && !surface.planes().cursor.iter().any(|p| p.handle == *handle))
```

**Evidence.** Lived with since 2026-10-28 on amdgpu (RDNA2 iGPU, 4K@120 HDMI):
cursor first-motion → scanout p95 7.9 ms, last avg 4.2 ms, no jumps; model test
that the plane only ever moves forward.

---

## 2. OutputDamageTracker: the bottom-most element is redrawn whole whenever the element count above it changes

**Problem.** The tracker damages an element whole when its index in the
render list changed (`last_z_index == z_index`). The bottom-most element —
typically a full-output wallpaper or background — changes index whenever
anything above it is added or removed (a window mapped, a shadow or blur
element added for one frame). Each time the whole output is redrawn, along
with everything over the background. On a weak iGPU at 4K this was the
heaviest frame of a focus change (up to 14.6 ms).

**Why it is safe to skip.** An element that was bottom-most last frame and is
bottom-most now has nothing under it to swap places with. Whatever changed
above it brings its own damage (new elements are damaged whole, removed ones
leave their old geometry as damage). The rule stays as is for every other
element, where two elements swapping places must both be redrawn.

**Patch** (`src/backend/renderer/damage/mod.rs`): remember the bottom
element's `Id` in the tracker state, and for that element, when it is still
the last in the list, compare its previous `last_z_index` instead of the new
index. ~15 lines; see `NOVAOS-PATCH.md` for the diff.

**Evidence.** Lived with since 2026-10-28; full-screen redraws on focus change
gone, pixel-for-pixel comparison of the composed frame unchanged
(`NOVA_SCENE=compare`).
