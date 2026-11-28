# Smithay 0.7.0, patched for NovaOS

This folder is [Smithay](https://github.com/Smithay/smithay) 0.7.0 as
published on crates.io (MIT, `LICENSE.txt`), with the changes below. The
workspace uses it through `[patch.crates-io]` in the root `Cargo.toml`;
`vendor/` is excluded from the workspace, so it is built as it is.

## Defer binding an unchanged render target (2026-11-27)

`OutputDamageTracker::render_output_with_bind` computes damage before it binds an offscreen target.
This restores the ordering of Smithay's earlier implementation with its explicit framebuffer API.
The existing `render_output` entry point passes its caller's bound target to the same implementation.
A bind failure invalidates the tracker so a retry repaints the target in full.
NovaOS uses this for the flat layer under moving windows. An unchanged layer still reports its elements'
presentation states. Its texture retains the normal GLES synchronization when sampled or written.
[Smithay before explicit framebuffers](https://github.com/Smithay/smithay/blob/1c7850ddbb7e5c45762fd33dbc41717294413c0c/src/backend/renderer/damage/mod.rs)

## What and why

**An unchanged cursor plane stays out of the atomic commit**
(`src/backend/drm/compositor/mod.rs`, `FrameState::build_planes`).

NovaOS moves the cursor between frames with the legacy cursor ioctl
(`drmModeMoveCursor`, as Mutter does since
[MR !4249](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/4249)):
the newest position goes on screen at the next scanout, not a frame later.
Frames in which only the pointer moved draw the cursor element where Smithay
last placed the plane, so `try_assign_cursor_plane` finds it unchanged
(`skip`). Smithay 0.7 still sends the whole state of every plane in use
with every commit (the note in `build_planes`: some drivers mishandle
partial updates that lack the primary plane), so each frame put the cursor
plane back where it had been: live on 2026-10-28 the cursor jumped back and
forth and showed twice, and a move while such a commit was queued made the
kernel wait for it (up to 12.9 ms). With this change a skipped cursor plane
is left out; the primary plane is still in every commit, so the commit is
not the kind the note is about.

Full commits (after a VT switch or a mode change) still carry every plane,
the cursor plane at Smithay's last place: the next move puts it right.

Design, measurements and the model test (`the_plane_only_ever_goes_forward`
in `crates/nova-comp/src/backend/udev/cursor_move.rs`):
`docs/FRAME-PACING.md`, 5h–5n. The mode is on by default since it was
checked live (`frame.cursor_outside_frames`, 5n).

The vendored `Cargo.toml` also allows rustc's warnings: as a path
dependency they would show in every build, as they do not for registry
crates.

## The diff against smithay 0.7.0

```diff
--- smithay-0.7.0/src/backend/drm/compositor/mod.rs
+++ vendor/smithay/src/backend/drm/compositor/mod.rs
@@ -799,7 +799,15 @@
                     // have to send planes we never used, but we include planes we want to reset or
                     // that explicitly changed represented by !state.skip and all planes currently in
                     // use represented by having an config defined.
-                    !state.skip || state.config.is_some()
+                    //
+                    // NovaOS patch (vendor/smithay/NOVAOS-PATCH.md): an unchanged
+                    // cursor plane (skip) stays out of the commit. Its whole state
+                    // sent again would put it back where this compositor last
+                    // placed it, while the compositor moves it between frames
+                    // with the legacy cursor ioctl. The primary plane is still in
+                    // every commit, so this is not the partial update the note
+                    // above is about.
+                    !state.skip || (state.config.is_some() && !surface.planes().cursor.iter().any(|p| p.handle == *handle))
                 } else {
                     state.config.is_some() || surface.claim_plane(*handle).is_some()
                 }
--- smithay-0.7.0/Cargo.toml
+++ vendor/smithay/Cargo.toml
@@ -433,3 +433,8 @@
 [profile.release-with-debug]
 debug = 2
 inherits = "release"
+
+# NovaOS: built as a path dependency, its warnings are not ours to fix
+# (crates.io caps lints of registry crates the same way).
+[lints.rust]
+warnings = "allow"
```

## Upstream

Both patches have been lived with since 2026-10-28 (stages 2–4 of the
frame work) and are still needed on Smithay's master of 2026-10-29. The
issues to file, written out, are in `UPSTREAM.md` next to this file. On
updating Smithay: re-apply the hunks to the new `build_planes` and
`OutputDamageTracker`, run `cargo test -p nova-comp cursor_move`, and
check the cursor live (`check-input-latency --live --uinput 20`,
`docs/FRAME-PACING.md`, «Как мерить»); the cursor moves outside the frames
always since stage 6 (6j).

## The bottom-most element keeps its place (2026-10-28)

**`src/backend/renderer/damage/mod.rs`, `OutputDamageTracker`.** Smithay
redraws an element whole when its index in the frame's list changed. The
wallpaper is always the last element, so its index moves with the count of
everything over it: a window raised by focus, a pane of glass made again, a
shadow drop more or less — and each time the whole 4K screen was redrawn,
every window and pane over the wallpaper with it (live: the heaviest
focus-change frames, up to 14.6 ms of the iGPU). The element that was
bottom-most before and is bottom-most now has nothing under it to change
places with; what changed over it brings its own damage. So its index is
compared as unchanged. Every other element keeps Smithay's rule (two
elements that swap places must both be redrawn). Measured in
`docs/FRAME-PACING.md`, 5p.

```diff
--- smithay-0.7.0/src/backend/renderer/damage/mod.rs
+++ vendor/smithay/src/backend/renderer/damage/mod.rs
@@ -180,6 +180,9 @@ struct RendererState {
     old_damage: VecDeque<Vec<Rectangle<i32, Physical>>>,
     opaque_regions: Vec<Rectangle<i32, Physical>>,
     clear_color: Option<Color32F>,
+    /// NovaOS patch (vendor/smithay/NOVAOS-PATCH.md): the bottom-most
+    /// element drawn last time.
+    bottom: Option<Id>,
 }
 
 /// Damage tracker for a single output
@@ -624,12 +627,23 @@ impl OutputDamageTracker {
         }
 
         // if the element has been moved or it's alpha or z index changed, damage it
+        let bottom = render_elements.len().saturating_sub(1);
         for (z_index, element) in render_elements.iter().enumerate() {
             let element_src = element.src();
             let element_geometry = element.geometry(output_scale);
             let element_transform = element.transform();
             let element_alpha = element.alpha();
             let element_last_state = self.last_state.elements.get(element.id());
+            // NovaOS patch (vendor/smithay/NOVAOS-PATCH.md): the bottom-most
+            // element that was bottom-most before has nothing under it to
+            // change places with; its index moves with the count of the
+            // elements over it, which bring their own damage. Without this
+            // a window raised or a pane of glass made again redrew a
+            // full-screen wallpaper whole.
+            let z_index = match element_last_state.and_then(|s| s.last_instances.first()) {
+                Some(last) if z_index == bottom && self.last_state.bottom.as_ref() == Some(element.id()) => last.last_z_index,
+                _ => z_index,
+            };
 
             if element_last_state
                 .map(|s| {
@@ -775,6 +789,7 @@ impl OutputDamageTracker {
         self.last_state.size = Some(output_geo.size);
         self.last_state.transform = Some(output_transform);
         self.last_state.elements = new_elements_state;
+        self.last_state.bottom = render_elements.last().map(|e| e.id().clone());
         self.last_state.old_damage.push_front(new_damage);
         self.last_state.opaque_regions.clear();
         self.last_state
```

## A place one of several instances left is damaged (2026-11-07)

**`src/backend/renderer/damage/mod.rs`, `OutputDamageTracker`.** Smithay
lets one element id be drawn at several places in a frame (its instances).
An id still drawn somewhere is not gone, and an instance whose geometry
matches one of before brings no damage; so when an id drawn at two places
is drawn at one, the place it left is never damaged and keeps its old
pixels. In NovaOS one texture is one id: the Помощник's header and a
message's bubble drawing the same string share it, and a chat renamed left
its old name's tail beside the new one («Готов ли ассистент? ⌄ готов?»,
#846; test `a_place_one_of_two_alike_left_is_drawn_again` in
`crates/nova-app/src/gl.rs`). Now every place of before that no instance
drawn now takes with the same geometry is damaged. Only ids drawn at
several places last frame are looked at.

```diff
--- smithay-0.7.0/src/backend/renderer/damage/mod.rs
+++ vendor/smithay/src/backend/renderer/damage/mod.rs
@@ -672,6 +672,28 @@ impl OutputDamageTracker {
             }
         }
 
+        // NovaOS patch (vendor/smithay/NOVAOS-PATCH.md): an element drawn at
+        // several places under one id (one texture: a string or an icon shown
+        // twice) and now drawn at fewer of them is not gone, and each place it
+        // is still drawn at matches one of before: the place it left was never
+        // damaged and kept its old pixels (NovaOS #846). Every place of before
+        // that no instance drawn now takes is damaged.
+        let several = |id: &Id| self.last_state.elements.get(id).is_some_and(|s| s.last_instances.len() > 1);
+        let now: Vec<(&Id, Rectangle<i32, Physical>)> = render_elements
+            .iter()
+            .filter(|e| several(e.id()))
+            .map(|e| (e.id(), e.geometry(output_scale)))
+            .collect();
+        for (id, state) in self.last_state.elements.iter() {
+            if state.last_instances.len() < 2 || !now.iter().any(|(i, _)| *i == id) {
+                continue;
+            }
+            for instance in &state.last_instances {
+                if !now.iter().any(|(i, g)| *i == id && *g == instance.last_geometry) {
+                    self.damage.extend(instance.last_geometry.intersection(output_geo));
+                }
+            }
+        }
+
         // damage regions no longer covered by opaque regions
         element_damage.clear();
         element_damage.extend_from_slice(&self.last_state.opaque_regions);
```

## A withdrawn X11 window is said to be withdrawn (2026-10-31)

**`src/xwayland/xwm/mod.rs`, `UnmapNotify`.** When a client unmaps its
window, ICCCM 4.1.4 has the window manager set `WM_STATE` to
WithdrawnState. Smithay reparents the window back to the root and drops its
frame, but `WM_STATE` stayed NormalState from the map. Wine waits for
WithdrawnState before it maps a window it hid again: Battle.net hid its
sign-in window for the «sign in with Google» popup and never showed it
again — only its tray icon was left (live, 2026-10-31; writing WithdrawnState
by hand brought the map request in the same millisecond). Check:
`scripts/check-x11-withdraw` (`x11-probe --withdraw 1`).

```diff
--- smithay-0.7.0/src/xwayland/xwm/mod.rs
+++ vendor/smithay/src/xwayland/xwm/mod.rs
@@ UnmapNotify @@
                         if let Some(frame) = state.mapped_onto.take() {
                             conn.destroy_window(frame)?;
                         }
                     }
+                    // NovaOS patch (vendor/smithay/NOVAOS-PATCH.md): ...
+                    if !surface.is_override_redirect() {
+                        conn.change_property32(
+                            PropMode::REPLACE,
+                            n.window,
+                            xwm.atoms.WM_STATE,
+                            xwm.atoms.WM_STATE,
+                            &[0 /*WithdrawnState*/, 0 /*WINDOW_NONE*/],
+                        )?;
+                    }
                 }
```

## The active X11 window is the compositor's to say (2026-10-31)

**`src/xwayland/xwm/mod.rs`, `FocusIn`/`FocusOut` and `X11Wm::set_active_window`.**
Smithay wrote `_NET_ACTIVE_WINDOW` from FocusIn and FocusOut. Those come to
the root, where FOCUS_CHANGE is selected, so `n.event` was always the root:
whenever the X focus moved, even inside one app, every X11 app was told the
desktop is active. Wine takes `_NET_ACTIVE_WINDOW` for its foreground window,
so it made the desktop foreground right after Battle.net opened its tray menu,
and the menu closed within ~4 ms (live, 2026-10-31; Wine trace
`_NET_ACTIVE_WINDOW 0x10020/<root>` → `set_foreground_window hwnd 0x10020`).
The handlers no longer write it. NovaOS calls `set_active_window` when another
X11 window gets its keyboard focus (`nova-comp/src/xwayland/active.rs`); when
the focus leaves X11 nothing is written, since telling Wine it is inactive and
then active again blackened Battle.net's sign-in page.

```diff
--- smithay-0.7.0/src/xwayland/xwm/mod.rs
+++ vendor/smithay/src/xwayland/xwm/mod.rs
@@ impl X11Wm @@
+    pub fn set_active_window(&mut self, window: Option<&X11Surface>) -> Result<(), ConnectionError> {
+        let active = window.map_or(self.screen.root, |w| w.window_id());
+        self.conn.change_property32(PropMode::REPLACE, self.screen.root,
+            self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[active])?;
+        self.conn.flush()?;
+        Ok(())
+    }
@@ handle_event @@
-        Event::FocusIn(n) => {
-            conn.change_property32(PropMode::REPLACE, xwm.screen.root,
-                xwm.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[n.event])?;
-        }
-        Event::FocusOut(n) => {
-            conn.change_property32(PropMode::REPLACE, xwm.screen.root,
-                xwm.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW, &[n.event])?;
-        }
+        // NovaOS patch: `_NET_ACTIVE_WINDOW` is not written from FocusIn/FocusOut. ...
```

## A window put back on the root keeps its place in X's pixels (2026-10-31)

**`src/xwayland/xwm/mod.rs`, `UnmapNotify`.** On unmap Smithay reparents the
window to the root at `state.geometry.loc`, which is logical; the reparent is
in X's pixels. At a client scale of 1.5 the window moved 1.5 times nearer the
top left corner: Battle.net's tray menu, shown again, was at 2311,42 in X
while Wine counted it at 3467,63 (checked by `xwininfo` in a headless copy).

```diff
@@ UnmapNotify @@
+                        let client_scale = xwm.client_scale.load(Ordering::Acquire);
                         conn.reparent_window(
                             n.window,
                             xwm.screen.root,
-                            state.geometry.loc.x as i16,
-                            state.geometry.loc.y as i16,
+                            (state.geometry.loc.x as f64 * client_scale).round() as i16,
+                            (state.geometry.loc.y as f64 * client_scale).round() as i16,
                         )?;
```

## A virtual GPU's cursor plane, with its hotspot (2026-11-02)

**`src/backend/drm/device/mod.rs`, `surface/{mod,atomic,gbm}.rs`,
`compositor/mod.rs`.** Since Linux 6.6–6.8 the virtual GPUs (vmwgfx,
virtio-gpu, qxl, vboxvideo) hide their cursor planes from an atomic client
unless it sets `DRM_CLIENT_CAP_CURSOR_PLANE_HOTSPOT` (6) and fills the plane's
`HOTSPOT_X`/`HOTSPOT_Y`: the host draws the guest's cursor itself, at its own
pointer, and must know where the tip is (Zack Rusin's series, kernel commit
9724ed6c). Smithay 0.7 (and master of 2026-10-29) does neither, so under
VMware NovaOS saw no cursor plane at all: the pointer was drawn into every
frame of a 3538×1919 screen, each motion a frame and a commit through the
virtual GPU (libinput: «event processing lagging behind by 141ms»), and the
host's own pointer showed beside it — two cursors (live, 2026-11-02; with
cap 6 the same card lists a cursor plane per CRTC, each with the two props).

The device asks for the cap right after `Atomic` and before the planes are
read (the order mutter !3337 and KWin !5541 got wrong first); real hardware
answers `EOPNOTSUPP`, which is only logged. `PlaneConfig` (surface and
compositor) carries `hotspot`; the atomic request writes it where the plane
has the props, 0 otherwise. `DrmCompositor::set_cursor_hotspot` takes the tip
in the cursor element's physical pixels (NovaOS sets it each frame from the
pointer and the topmost cursor element, `backend/udev/draw.rs`); it goes
through the output transform like the element and is clamped into the
plane. A new hotspot alone keeps an otherwise unchanged cursor plane in the
commit (`skip` is false then).

Done the same way: mutter !3337, KWin !4746 and !5541, wlroots !4621.

## A context that hears of GPU resets (2026-11-23)

**`src/backend/egl/context.rs`, `EGLContext::new_lose_on_reset`.** A
configless context made with `EGL_EXT_create_context_robustness`'s
`EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT =
EGL_LOSE_CONTEXT_ON_RESET_EXT` (and the priority hint, as
`new_with_priority`). Smithay 0.7 (and master a38bb70, issue Smithay#978)
never asks for it, and Mesa's radeonsi aborts the process when the kernel
resets a queue of a context made without it (`amdgpu_ctx_set_sw_reset_status`:
the compositor left three seconds after its ring's reset, NovaOS #1533).
With it the driver records the reset and `glGetGraphicsResetStatusKHR`
answers, so NovaOS makes a new renderer (#998,
`crates/nova-comp/src/backend/gpu_reset/`). Without the extension it fails
with `EglExtensionNotSupported` and NovaOS takes the plain context, as
before. Robust buffer access is not asked for (wlroots does not either:
the strategy alone sets Mesa's lose-context flag). The context shares with
none: a shared one inherits the old `ContextId` and with it textures of the
lost context. Done the same way: wlroots render/egl.c (MR !4606), KWin
`EglContext` (robust candidates first).

```diff
--- smithay-0.7.0/src/backend/egl/context.rs
+++ vendor/smithay/src/backend/egl/context.rs
@@ -195,12 +195,36 @@
         Self::new_internal(display, Some(share), Some((attributes, reqs)), Some(priority))
     }
 
+    /// NovaOS patch (vendor/smithay/NOVAOS-PATCH.md): a configless context
+    /// that hears of GPU resets: `EGL_EXT_create_context_robustness` with
+    /// `EGL_LOSE_CONTEXT_ON_RESET_EXT`, so that `glGetGraphicsResetStatus`
+    /// tells the compositor its context is gone and it can make a new one.
+    /// Without the extension this fails with
+    /// [`Error::EglExtensionNotSupported`]; the caller falls back to
+    /// [`EGLContext::new_with_priority`].
+    pub fn new_lose_on_reset(display: &EGLDisplay, priority: Option<ContextPriority>) -> Result<EGLContext, Error> {
+        if !display.extensions().iter().any(|x| x == "EGL_EXT_create_context_robustness") {
+            return Err(Error::EglExtensionNotSupported(&["EGL_EXT_create_context_robustness"]));
+        }
+        Self::new_internal_with(display, None, None, priority, true)
+    }
+
     fn new_internal(
         display: &EGLDisplay,
         shared: Option<&EGLContext>,
         config: Option<(GlAttributes, PixelFormatRequirements)>,
         priority: Option<ContextPriority>,
     ) -> Result<EGLContext, Error> {
+        Self::new_internal_with(display, shared, config, priority, false)
+    }
+
+    fn new_internal_with(
+        display: &EGLDisplay,
+        shared: Option<&EGLContext>,
+        config: Option<(GlAttributes, PixelFormatRequirements)>,
+        priority: Option<ContextPriority>,
+        lose_on_reset: bool,
+    ) -> Result<EGLContext, Error> {
         let span = info_span!(parent: &display.span, "egl_context", ptr = tracing::field::Empty, shared = tracing::field::Empty);
         let _guard = span.enter();
 
@@ -287,6 +311,14 @@
             }
         }
 
+        if lose_on_reset {
+            // NovaOS patch: the reset strategy only; robust buffer access is
+            // not asked for (it costs bounds checks and is not needed to learn
+            // of a reset), as wlroots does.
+            context_attributes.push(ffi::egl::CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT as i32);
+            context_attributes.push(ffi::egl::LOSE_CONTEXT_ON_RESET_EXT as i32);
+        }
+
         context_attributes.push(ffi::egl::NONE as i32);
 
         trace!("Creating EGL context...");
```
