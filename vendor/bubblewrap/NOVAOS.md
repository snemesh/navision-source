# bubblewrap 0.11.1 for NovaOS

The agents' cage (`crates/nova-cage`) needs bubblewrap 0.10 or newer
(`--overlay-src`, `--tmp-overlay`). Ubuntu 26.04 has 0.11; 24.04 has 0.9
and 22.04 0.6. There `scripts/build-bwrap` builds this copy as
`target/release/nova-bwrap`, and `scripts/install-bwrap` puts it at
`/usr/local/libexec/nova-bwrap`, which the cage then takes.

Unchanged from the release
https://github.com/containers/bubblewrap/releases/download/v0.11.1/bubblewrap-0.11.1.tar.xz
(sha256 c1b7455a1283b1295879a46d5f001dfd088c0bb0f238abb5e128b3583a246f71),
less what the build does not use: `tests/`, `ci/`, `demos/`, `packaging/`,
the picture and the release tools. License: LGPL-2.0-or-later (`COPYING`).
