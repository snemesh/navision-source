// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's scale: wp-fractional-scale with a viewport when the
//! compositor has them, else the integer scale of the outputs.

use super::Client;
use smithay_client_toolkit::{
    output::{OutputHandler, OutputState},
    reexports::{
        client::{protocol::wl_output::WlOutput, Connection, Dispatch, Proxy, QueueHandle},
        protocols::wp::{
            fractional_scale::v1::client::{
                wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
                wp_fractional_scale_v1::{self, WpFractionalScaleV1},
            },
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    },
};

impl Client {
    pub(super) fn scale(&self) -> f64 {
        self.fractional_scale.unwrap_or(self.int_scale as f64)
    }

    /// The largest integer scale of the outputs: a first guess before the
    /// compositor says which one the window is on.
    pub(super) fn output_scale(&self) -> i32 {
        self.output_state.outputs().filter_map(|o| self.output_state.info(&o)).map(|i| i.scale_factor).max().unwrap_or(1).max(1)
    }
}

impl Dispatch<WpFractionalScaleManagerV1, ()> for Client {
    fn event(_: &mut Self, _: &WpFractionalScaleManagerV1, _: <WpFractionalScaleManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WpFractionalScaleV1, ()> for Client {
    fn event(c: &mut Self, _: &WpFractionalScaleV1, event: wp_fractional_scale_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            let scale = scale as f64 / 120.0;
            if c.fractional_scale != Some(scale) {
                c.fractional_scale = Some(scale);
                c.dirty = true;
            }
        }
    }
}

impl Dispatch<WpViewporter, ()> for Client {
    fn event(_: &mut Self, _: &WpViewporter, _: <WpViewporter as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WpViewport, ()> for Client {
    fn event(_: &mut Self, _: &WpViewport, _: <WpViewport as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl OutputHandler for Client {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}
