#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""A GTK 3 window and a message dialog of it, as Electron opens one (Claude
Desktop's «Claude еще работает»), or with --chooser a file chooser, or with
--nested an «Open With…» dialog and an error box of that dialog, as the
desktop portal shows them (the box answers OK by closing: `response N` and
`closed` on stdout), or with --keyring the keyring's password prompt as
gcr-prompter shows it (alone, with no window under it), or with --plain the
window alone, ending with it (`scripts/check-foreign-launch`). Through
ctypes: the server has GTK 3 but neither its headers nor PyGObject. For
looking at NovaOS's GTK look (`scripts/check-app-look`):

    scripts/gtk3_dialog.py [--title TITLE] [--chooser | --nested | --keyring | --plain] [--dark]
"""

import ctypes
import sys
from ctypes import c_char_p, c_int, c_void_p

P = c_void_p
gtk = ctypes.CDLL("libgtk-3.so.0")
gobject = ctypes.CDLL("libgobject-2.0.so.0")


def fn(name, res, *args):
    f = getattr(gtk, name)
    f.restype = res
    f.argtypes = list(args)
    return f


def main():
    args = sys.argv[1:]
    title = args[args.index("--title") + 1] if "--title" in args else "gtk3 probe"
    fn("gtk_init", None, P, P)(None, None)
    if "--dark" in args:
        settings = fn("gtk_settings_get_default", P)()
        gobject.g_object_set.argtypes = [P, c_char_p, c_int, P]
        gobject.g_object_set(settings, b"gtk-application-prefer-dark-theme", 1, None)
    if "--keyring" in args:
        keyring(title)
        return
    win = fn("gtk_window_new", P, c_int)(0)
    fn("gtk_window_set_title", None, P, c_char_p)(win, title.encode())
    fn("gtk_window_set_default_size", None, P, c_int, c_int)(win, 900, 600)
    fn("gtk_widget_show_all", None, P)(win)
    if "--plain" in args:
        quit_on_destroy(win)
        return
    if "--nested" in args:
        nested(win, title)
        return
    if "--chooser" in args:
        new = gtk.gtk_file_chooser_dialog_new
        new.restype = P
        dialog = new(b"\xd0\x9e\xd1\x82\xd0\xba\xd1\x80\xd1\x8b\xd1\x82\xd1\x8c", P(win), c_int(0),
                     "Отмена".encode(), c_int(-6), "Открыть".encode(), c_int(-3), None)
    else:
        new = gtk.gtk_message_dialog_new
        new.restype = P
        dialog = new(P(win), c_int(3), c_int(1), c_int(0), b"%s", "Claude еще работает".encode())
        secondary = gtk.gtk_message_dialog_format_secondary_text
        secondary.argtypes = None
        secondary(P(dialog), b"%s", "Claude работает в 4 сессиях. Если выйти сейчас, эта работа будет прервана.".encode())
        add = fn("gtk_dialog_add_button", P, P, c_char_p, c_int)
        for i, label in enumerate(("Всё равно выйти", "Подождать Claude", "Отмена")):
            add(dialog, label.encode(), i + 1)
        fn("gtk_dialog_set_default_response", None, P, c_int)(dialog, 2)
    fn("gtk_window_set_title", None, P, c_char_p)(dialog, (title + " dialog").encode())
    fn("gtk_widget_show_all", None, P)(dialog)
    fn("gtk_main", None)()


RESPONSE = ctypes.CFUNCTYPE(None, P, c_int, P)
DESTROYED = ctypes.CFUNCTYPE(None, P, P)


def nested(win, title):
    """«Open With…» over the window, and over it an error box closed by OK."""
    new = gtk.gtk_dialog_new_with_buttons
    new.restype = P
    chooser = new((title + " open with").encode(), P(win), c_int(3), b"Cancel", c_int(-6), None)
    fn("gtk_window_set_default_size", None, P, c_int, c_int)(chooser, 460, 420)
    fn("gtk_widget_show_all", None, P)(chooser)
    box = gtk.gtk_message_dialog_new
    box.restype = P
    # As the portal does: the box is not modal, its parent is.
    error = box(P(chooser), c_int(0), c_int(3), c_int(1), b"%s", b"Failed to start Software")
    secondary = gtk.gtk_message_dialog_format_secondary_text
    secondary.argtypes = None
    secondary(P(error), b"%s", "Failed to execute child process “gnome-software” (No such file or directory)".encode())
    fn("gtk_window_set_title", None, P, c_char_p)(error, (title + " error").encode())

    def on_response(dialog, response, _data):
        print("response %d" % response, flush=True)
        fn("gtk_widget_destroy", None, P)(dialog)

    def on_destroy(_widget, _data):
        print("closed", flush=True)

    keep = [RESPONSE(on_response), DESTROYED(on_destroy)]
    connect = gobject.g_signal_connect_data
    connect.argtypes = [P, c_char_p, P, P, P, c_int]
    connect(error, b"response", ctypes.cast(keep[0], P), None, None, 0)
    connect(error, b"destroy", ctypes.cast(keep[1], P), None, None, 0)
    fn("gtk_widget_show_all", None, P)(error)
    fn("gtk_main", None)()


def quit_on_destroy(win):
    """The window alone; the program ends when it is closed."""
    def on_destroy(_widget, _data):
        fn("gtk_main_quit", None)()

    keep = DESTROYED(on_destroy)
    connect = gobject.g_signal_connect_data
    connect.argtypes = [P, c_char_p, P, P, P, c_int]
    connect(win, b"destroy", ctypes.cast(keep, P), None, None, 0)
    fn("gtk_main", None)()


def keyring(title):
    """gcr's password prompt, as gnome-keyring asks to unlock «Login»."""
    gcr = ctypes.CDLL("libgcr-ui-3.so.1")
    gcr.gcr_prompt_dialog_get_type.restype = ctypes.c_size_t
    new = gobject.g_object_new
    new.restype = P
    new.argtypes = None
    dialog = new(ctypes.c_size_t(gcr.gcr_prompt_dialog_get_type()), None)
    # As gcr-prompter does: after the dialog is made (its labels follow changes only).
    put = gobject.g_object_set
    put.argtypes = None
    put(P(dialog), b"title", title.encode(), b"message", b"Authentication required",
        b"description", "An application wants access to the keyring “Login”, but it is locked".encode(),
        b"continue-label", b"Unlock", b"cancel-label", b"Cancel", None)
    password = gcr.gcr_prompt_password_async
    password.argtypes = [P, P, P, P]
    password(dialog, None, None, None)
    fn("gtk_main", None)()


if __name__ == "__main__":
    main()
