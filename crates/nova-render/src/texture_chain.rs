// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Texture convolution passes chained in one renderer frame: for a backdrop, what is under the glass,
//! the halves, the blur across and the blur down, each into its own
//! texture through a framebuffer of ours, instead of a frame each. The
//! frame is bound to the last texture, which nothing in it reads: a target
//! the renderer binds is locked for writing until the frame ends.
//!
//! Every frame of the renderer ends in a flush with a fence the kernel
//! makes: a submission of its own. On a busy GPU each one held the main
//! thread for about a millisecond, and a window of glass over a window that
//! draws all the time (its buttons, its body) made a dozen of them a frame:
//! 17–20 ms of a 8.3 ms period. Chained, a backdrop is one submission.
//!
//! The renderer's frame keeps its projection: drawing its whole size into
//! a target of another size with the viewport of that target fills the
//! target, as a frame of the target's own size would.

use smithay::{
    backend::renderer::{
        gles::{ffi, GlesError, GlesFrame, GlesRenderer, GlesTexProgram, GlesTexture, Uniform},
        Color32F, Frame,
    },
    utils::{Buffer, Physical, Rectangle, Transform},
};

/// A framebuffer of our own the steps are drawn through, made once per
/// renderer. It lives as long as the renderer's context (the compositor's
/// output it draws for): a context gone takes its objects with it.
pub(crate) fn framebuffer(renderer: &mut GlesRenderer) -> Result<ffi::types::GLuint, GlesError> {
    renderer.with_context(|gl| {
        let mut fbo = 0;
        // SAFETY: the renderer made its context current; one name is written.
        unsafe { gl.GenFramebuffers(1, &mut fbo) };
        fbo
    })
}

/// A short-lived convolution chain, releasing its framebuffer on success
/// and on a draw error. Unlike a persistent backdrop, a text rasterizer may
/// be dropped while its renderer survives: it must not leave a GL name behind.
pub(crate) fn with_framebuffer<T>(renderer: &mut GlesRenderer,
    draw: impl FnOnce(&mut GlesRenderer, ffi::types::GLuint) -> Result<T, GlesError>) -> Result<T, GlesError>
{
    let fbo = framebuffer(renderer)?;
    let result = draw(renderer, fbo);
    let deleted = renderer.with_context(|gl| {
        // SAFETY: the owning context is current and the draw has finished;
        // deleting the name is safe while submitted GPU commands complete.
        unsafe { gl.DeleteFramebuffers(1, &fbo) };
    });
    result.and_then(|value| deleted.map(|()| value))
}

/// Draw `from` (`from_px` texels) over the whole of `to` (`to_px`) through
/// `program`, inside `frame`, whose own size is `full`; with `only`, just
/// those parts of it (in the frame's coordinates, apart), drawn over what
/// `to` holds: what is drawn under glass is opaque, so each texel drawn
/// takes the place of the one there ([`crate::backdrop`]).
#[allow(clippy::too_many_arguments)] // a GPU draw: the frame, its size, our framebuffer, from, to, and the shader with its uniforms
pub(crate) fn step(
    frame: &mut GlesFrame<'_, '_>,
    full: Rectangle<i32, Physical>,
    fbo: ffi::types::GLuint,
    from: &GlesTexture,
    from_px: (i32, i32),
    to: &GlesTexture,
    to_px: (i32, i32),
    program: Option<&GlesTexProgram>,
    uniforms: &[Uniform<'_>],
    only: Option<&[Rectangle<i32, Physical>]>,
) -> Result<(), GlesError> {
    target(frame, fbo, to, to_px)?;
    let all = [full];
    let parts = match only {
        Some(parts) => parts,
        None => {
            frame.clear(Color32F::TRANSPARENT, &all)?;
            &all
        }
    };
    let src = Rectangle::<f64, Buffer>::from_size((from_px.0 as f64, from_px.1 as f64).into());
    frame.render_texture_from_to(from, src, full, parts, &[], Transform::Normal, 1.0, program, uniforms)
}

/// Draw what follows in `frame` into `to` (`to_px`), through our framebuffer.
pub(crate) fn target(frame: &mut GlesFrame<'_, '_>, fbo: ffi::types::GLuint, to: &GlesTexture, to_px: (i32, i32)) -> Result<(), GlesError> {
    frame.with_context(|gl| {
        // SAFETY: the frame's context is current; `to` is a live texture of
        // this context, attached to our framebuffer until the next target.
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, fbo);
            gl.FramebufferTexture2D(ffi::FRAMEBUFFER, ffi::COLOR_ATTACHMENT0, ffi::TEXTURE_2D, to.tex_id(), 0);
            gl.Viewport(0, 0, to_px.0, to_px.1);
        }
    })
}

/// Let go of the last target: our framebuffer holds no texture between
/// backdrops (one dropped meanwhile is then freed at once).
pub(crate) fn detach(frame: &mut GlesFrame<'_, '_>, fbo: ffi::types::GLuint) -> Result<(), GlesError> {
    frame.with_context(|gl| {
        // SAFETY: the frame's context is current; this unbinds our attachment.
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, fbo);
            gl.FramebufferTexture2D(ffi::FRAMEBUFFER, ffi::COLOR_ATTACHMENT0, ffi::TEXTURE_2D, 0, 0);
        }
    })
}
