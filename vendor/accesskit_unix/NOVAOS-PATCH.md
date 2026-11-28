# accesskit_unix 0.24.1, patched for NovaOS

This folder is AccessKit's Unix adapter
([accesskit_unix](https://github.com/AccessKit/accesskit) 0.24.1, MIT OR
Apache-2.0) as published on crates.io, with the change below. The workspace
uses it through `[patch.crates-io]` in the root `Cargo.toml`; `vendor/` is
excluded from the workspace. The first commit that brought it here is the
crate unchanged, so `git log -p vendor/accesskit_unix` shows only the patch.

## What and why

**An app's tree comes back on a restarted accessibility bus** (#1579,
`src/context.rs`, `run_event_loop`).

The adapter's event loop is one per process. Upstream it connects to the
accessibility bus only when `org.a11y.Status.IsEnabled` changes. When the bus
was restarted under a running app (`systemctl --user restart
at-spi-dbus-bus`: a new launcher owns `org.a11y.Bus`, a new bus daemon and
registry), `IsEnabled` stayed on and no change came. The first call on the
old bus failed, and its error ended the loop: the process kept no tree on
any bus until it was restarted. Live on 2026-11-15 the Помощник window was
missing for agents' `ui_*` tools while a Monitor started later was there.

With the patch:

- the loop also listens for `NameOwnerChanged` of `org.a11y.Bus` on the
  session bus (a signal: nothing is polled). On a new owner it drops the old
  bus, deactivates every adapter, reads `IsEnabled` from the new launcher
  (past the proxy's cache), and if it is on connects and activates the
  adapters again, each with its full tree;
- a failed call on the bus no longer ends the loop (only the errors AccessKit
  itself treats as unrecoverable do);
- every change of `IsEnabled` rebinds the same way, so a second «on» does not
  leave active trees on a bus that was replaced.

The check is `scripts/check-own-a11y` (its `bus-restart` part): Files is on
the bus, the launcher and its bus are killed and started again, and Files
is there and takes AT-SPI's actions again, its process unchanged.
