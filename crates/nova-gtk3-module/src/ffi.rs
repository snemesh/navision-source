// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The few GLib and GTK 3 functions the module calls, found by name in the
//! process that loaded it (GTK 3 is there already): nothing is linked, and
//! a GTK without one of them gets no layout rather than a crash.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr};
use std::sync::OnceLock;

pub type GType = usize;
pub type Ptr = *mut c_void;
pub type Hook = unsafe extern "C" fn(hint: Ptr, n: c_uint, values: *const c_void, data: Ptr) -> c_int;

/// A `GList` node.
#[repr(C)]
pub struct GList {
    pub data: Ptr,
    pub next: *mut GList,
    pub prev: *mut GList,
}

macro_rules! table {
    ($($field:ident: $ty:ty = $name:literal,)*) => {
        pub struct Gtk { $(pub $field: $ty,)* }

        impl Gtk {
            fn find() -> Option<Self> {
                // SAFETY: each symbol is the function of that name and C type in GLib or GTK 3.
                unsafe { Some(Self { $($field: std::mem::transmute::<Ptr, $ty>(symbol($name)?),)* }) }
            }
        }
    };
}

table! {
    type_is_a: unsafe extern "C" fn(Ptr, GType) -> c_int = c"g_type_check_instance_is_a",
    widget_type: unsafe extern "C" fn() -> GType = c"gtk_widget_get_type",
    message_dialog_type: unsafe extern "C" fn() -> GType = c"gtk_message_dialog_get_type",
    label_type: unsafe extern "C" fn() -> GType = c"gtk_label_get_type",
    dialog_type: unsafe extern "C" fn() -> GType = c"gtk_dialog_get_type",
    transient_for: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_window_get_transient_for",
    get_modal: unsafe extern "C" fn(Ptr) -> c_int = c"gtk_window_get_modal",
    set_modal: unsafe extern "C" fn(Ptr, c_int) = c"gtk_window_set_modal",
    class_ref: unsafe extern "C" fn(GType) -> Ptr = c"g_type_class_ref",
    signal_lookup: unsafe extern "C" fn(*const c_char, GType) -> c_uint = c"g_signal_lookup",
    add_hook: unsafe extern "C" fn(c_uint, u32, Hook, Ptr, Ptr) -> c_ulong = c"g_signal_add_emission_hook",
    peek_pointer: unsafe extern "C" fn(*const c_void) -> Ptr = c"g_value_peek_pointer",
    get_data: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr = c"g_object_get_data",
    set_data: unsafe extern "C" fn(Ptr, *const c_char, Ptr) = c"g_object_set_data",
    object_get: unsafe extern "C" fn(Ptr, *const c_char, ...) = c"g_object_get",
    list_free: unsafe extern "C" fn(*mut GList) = c"g_list_free",
    free: unsafe extern "C" fn(Ptr) = c"g_free",
    settings: unsafe extern "C" fn() -> Ptr = c"gtk_settings_get_default",
    message_area: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_message_dialog_get_message_area",
    message_image: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_message_dialog_get_image",
    action_area: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_dialog_get_action_area",
    children: unsafe extern "C" fn(Ptr) -> *mut GList = c"gtk_container_get_children",
    titlebar: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_window_get_titlebar",
    set_xalign: unsafe extern "C" fn(Ptr, f32) = c"gtk_label_set_xalign",
    set_justify: unsafe extern "C" fn(Ptr, c_int) = c"gtk_label_set_justify",
    set_attributes: unsafe extern "C" fn(Ptr, Ptr) = c"gtk_label_set_attributes",
    set_halign: unsafe extern "C" fn(Ptr, c_int) = c"gtk_widget_set_halign",
    set_valign: unsafe extern "C" fn(Ptr, c_int) = c"gtk_widget_set_valign",
    hide: unsafe extern "C" fn(Ptr) = c"gtk_widget_hide",
    style_context: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_widget_get_style_context",
    add_class: unsafe extern "C" fn(Ptr, *const c_char) = c"gtk_style_context_add_class",
    set_layout: unsafe extern "C" fn(Ptr, c_int) = c"gtk_button_box_set_layout",
    set_homogeneous: unsafe extern "C" fn(Ptr, c_int) = c"gtk_box_set_homogeneous",
    set_non_homogeneous: unsafe extern "C" fn(Ptr, Ptr, c_int) = c"gtk_button_box_set_child_non_homogeneous",
    get_layout: unsafe extern "C" fn(Ptr) -> c_int = c"gtk_button_box_get_layout",
    get_parent: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_widget_get_parent",
    margin_start: unsafe extern "C" fn(Ptr, c_int) = c"gtk_widget_set_margin_start",
    margin_end: unsafe extern "C" fn(Ptr, c_int) = c"gtk_widget_set_margin_end",
    margin_top: unsafe extern "C" fn(Ptr, c_int) = c"gtk_widget_set_margin_top",
    margin_bottom: unsafe extern "C" fn(Ptr, c_int) = c"gtk_widget_set_margin_bottom",
    set_spacing: unsafe extern "C" fn(Ptr, c_int) = c"gtk_box_set_spacing",
    reorder: unsafe extern "C" fn(Ptr, Ptr, c_int) = c"gtk_box_reorder_child",
    has_default: unsafe extern "C" fn(Ptr) -> c_int = c"gtk_widget_has_default",
    has_class: unsafe extern "C" fn(Ptr, *const c_char) -> c_int = c"gtk_style_context_has_class",
    type_name: unsafe extern "C" fn(Ptr) -> *const c_char = c"g_type_name_from_instance",
    content_area: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_dialog_get_content_area",
    grid_type: unsafe extern "C" fn() -> GType = c"gtk_grid_get_type",
    child_get: unsafe extern "C" fn(Ptr, Ptr, *const c_char, ...) = c"gtk_container_child_get",
    border_width: unsafe extern "C" fn(Ptr, c_uint) = c"gtk_container_set_border_width",
    row_spacing: unsafe extern "C" fn(Ptr, c_uint) = c"gtk_grid_set_row_spacing",
    toplevel: unsafe extern "C" fn(Ptr) -> Ptr = c"gtk_widget_get_toplevel",
}

/// The libraries the functions live in, when the app has them loaded:
/// one that opened GTK itself with local symbols (Chromium, Electron) has
/// none of them in the global scope.
const LIBRARIES: [&CStr; 3] = [c"libgtk-3.so.0", c"libgobject-2.0.so.0", c"libglib-2.0.so.0"];

fn symbol(name: &CStr) -> Option<Ptr> {
    // SAFETY: dlsym with a NUL-terminated name, on the default scope or on
    // a library that is already loaded (RTLD_NOLOAD opens nothing new).
    unsafe {
        let p = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
        if !p.is_null() {
            return Some(p);
        }
        for lib in LIBRARIES {
            let handle = libc::dlopen(lib.as_ptr(), libc::RTLD_NOLOAD | libc::RTLD_LAZY);
            if handle.is_null() {
                continue;
            }
            let p = libc::dlsym(handle, name.as_ptr());
            libc::dlclose(handle);
            if !p.is_null() {
                return Some(p);
            }
        }
        None
    }
}

/// GTK 3's functions, when all of them are there.
pub fn gtk() -> Option<&'static Gtk> {
    static GTK: OnceLock<Option<Gtk>> = OnceLock::new();
    GTK.get_or_init(Gtk::find).as_ref()
}

/// The widgets of a container, in order.
///
/// # Safety
/// `container` is a live `GtkContainer`.
pub unsafe fn children(g: &Gtk, container: Ptr) -> Vec<Ptr> {
    let list = (g.children)(container);
    let mut out = Vec::new();
    let mut at = list;
    while !at.is_null() {
        out.push((*at).data);
        at = (*at).next;
    }
    if !list.is_null() {
        (g.list_free)(list);
    }
    out
}
