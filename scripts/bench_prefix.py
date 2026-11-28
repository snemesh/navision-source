# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Other desktops for `scripts/bench-compare` without installing them:
Ubuntu's packages unpacked into a folder of the benchmark's own
(`scripts/bench-desktops`), and the environment that makes their programs
find their libraries, plugins, schemas and data there instead of under
/usr. Nothing is written outside that folder; the machine's packages stay
as they were.
"""

import glob
import os

ARCH = "x86_64-linux-gnu"


def _join(*parts):
    return ":".join(p for p in parts if p)


def env(prefix, base):
    """Variables for a program unpacked under `prefix` (its usr/), over
    `base` (the run's environment); `base` itself when there is no prefix."""
    if not prefix or not os.path.isdir(os.path.join(prefix, "usr")):
        return {}
    usr = os.path.join(prefix, "usr")
    lib = os.path.join(usr, "lib", ARCH)
    # Libraries sit in lib/ARCH and in private folders under it
    # (mutter-N, libweston-N, gnome-shell, …) that the binaries' RUNPATH
    # names by their /usr path.
    libdirs = [lib] + sorted(d for d in glob.glob(os.path.join(lib, "*")) if os.path.isdir(d) and glob.glob(os.path.join(d, "*.so*")))
    libdirs += sorted(d for d in glob.glob(os.path.join(usr, "lib", "*")) if os.path.isdir(d) and glob.glob(os.path.join(d, "*.so*")))
    share = os.path.join(usr, "share")
    # Typelibs too: GJS's (GjsPrivate), mutter-N's (Meta, Clutter) and
    # GNOME Shell's (Shell, St) private folders, which the programs name by
    # their /usr path.
    typelibs = sorted({os.path.dirname(t) for t in glob.glob(os.path.join(usr, "lib", "**", "*.typelib"), recursive=True)})
    got = {
        "PATH": _join(os.path.join(usr, "bin"), base.get("PATH")),
        "LD_LIBRARY_PATH": _join(*libdirs, base.get("LD_LIBRARY_PATH")),
        "XDG_DATA_DIRS": _join(share, base.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"),
        "GI_TYPELIB_PATH": _join(*typelibs, base.get("GI_TYPELIB_PATH")),
        "QT_PLUGIN_PATH": _join(os.path.join(lib, "qt6", "plugins"), base.get("QT_PLUGIN_PATH")),
        "QML_IMPORT_PATH": _join(os.path.join(lib, "qt6", "qml"), base.get("QML_IMPORT_PATH")),
        "QML2_IMPORT_PATH": _join(os.path.join(lib, "qt6", "qml"), base.get("QML2_IMPORT_PATH")),
    }
    schemas = os.path.join(share, "glib-2.0", "schemas")
    if os.path.exists(os.path.join(schemas, "gschemas.compiled")):
        got["GSETTINGS_SCHEMA_DIR"] = schemas
    # GWeather (GNOME Shell's clock and weather) opens its database by a
    # path built in, or by this.
    locations = glob.glob(os.path.join(lib, "libgweather-*", "Locations.bin"))
    if locations:
        got["LIBGWEATHER_LOCATIONS_PATH"] = locations[0]
    # Weston loads its backends and renderers from a path built in; this
    # map (libweston's own variable) points each module at the unpacked one.
    mods = glob.glob(os.path.join(lib, "libweston-*", "*.so")) + glob.glob(os.path.join(lib, "weston", "*.so"))
    if mods:
        got["WESTON_MODULE_MAP"] = ";".join("%s=%s" % (os.path.basename(m), m) for m in sorted(mods))
    return got


def dbus_config(prefix, folder):
    """A session bus config for `dbus-run-session --config-file` that can
    start the services unpacked under `prefix` (kactivitymanagerd for
    plasmashell, the calendar server for GNOME Shell, …): their .service
    files name their programs by /usr paths, so copies in `folder` name the
    unpacked ones and are looked at before the machine's. None when there
    is nothing to add."""
    src = os.path.join(prefix or "/nonexistent", "usr", "share", "dbus-1", "services")
    if not os.path.isdir(src):
        return None
    services = os.path.join(folder, "dbus-services")
    os.makedirs(services, exist_ok=True)
    for path in glob.glob(os.path.join(src, "*.service")):
        lines = []
        with open(path) as f:
            for line in f:
                if line.startswith("Exec="):
                    prog, _, rest = line[len("Exec="):].rstrip("\n").partition(" ")
                    unpacked = os.path.join(prefix, prog.lstrip("/"))
                    if prog.startswith("/") and os.path.exists(unpacked):
                        line = "Exec=%s%s%s\n" % (unpacked, " " if rest else "", rest)
                elif line.startswith("SystemdService="):
                    continue  # no systemd user manager behind this bus: dbus starts Exec itself
                lines.append(line)
        with open(os.path.join(services, os.path.basename(path)), "w") as f:
            f.writelines(lines)
    conf = os.path.join(folder, "dbus-session.conf")
    with open(conf, "w") as f:
        # The first folder named wins for a service both have, so ours
        # comes before the machine's session.conf (which names the
        # unpatched copies again through XDG_DATA_DIRS).
        f.write('<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"\n'
                ' "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">\n'
                "<busconfig>\n  <servicedir>%s</servicedir>\n  <include>/usr/share/dbus-1/session.conf</include>\n</busconfig>\n" % services)
    return conf
