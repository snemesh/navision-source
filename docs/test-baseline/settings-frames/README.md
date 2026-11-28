# Settings golden frames

`manifest.json` is the baseline of `scripts/check-settings-frames`, recorded
again from the Settings app's window when the panel left the compositor (step
3d, 2026-10-27): every Settings section (14), light and dark at
scale 1, plus `00-appearance-light` and `07-shortcuts-dark` at scale 2 — 30
frames, 1440x900 logical, dust and drift off, wallpaper dawn, accent indigo.
Each entry has the sha256 of the frame's RGBA pixels with the clock's corner
of the top bar (`mask`) zeroed.

Recorded again on 2026-10-27 (PR «rework-compat»): Settings open inside the
room for windows (between the top bar and the dock), so at 1440×900 the
window stands 2 px higher than the panel's 96 px (its bottom was 2 px past
the room's); the glass behind it shows the wallpaper 2 px lower (±1–2 of 255).
Внешний вид also has the new subtitle of «Оформлять другие приложения»
(5afdbf71, merged after the last recording). PNGs:
`/srv/scratch/claude-tmp/baseline/settings-frames-app-compat/`.

Recorded again on 2026-10-27 (sn/layout-fixes, on purpose): in the app's own
window the sidebar's search goes up into the title band (10 px from the
panel's top, as from its sides), so the search and every row of the sidebar
stand 34 px higher; on the dark theme an empty field's placeholder is the
primary text at 70 % (3.7:1 on the field instead of 2.3:1); the top bar's
glass over it differs by ±2 of 255 in the dark frames. Nothing else moved.
PNGs: `/srv/scratch/claude-tmp/baseline/settings-frames-layout-fixes/`.

Recorded again on 2026-10-28 (main `1f20ff6b`, on purpose: PR 379, the dock
magnifying under the pointer): Стол и Док has the rows «Увеличение» and
«Размер увеличения»; in every frame the dock's Chrome and Claude pictures differ
by up to 26–28 of 255, as an icon is now decoded at 192 px, not 128
(`nova-comp/src/programs/names.rs`, `ICON_PX`). Nothing else moved. PNGs:
`/srv/scratch/claude-tmp/baseline/settings-frames/`.

Only the hashes are in git. The PNGs are ~54 MB (1.5 MB each at scale 1, ~6 MB
at scale 2: the wallpaper's gradient does not compress), over the budget for
the repo, so they live on the build server in
the folder the manifest's `png_dir` names.
Compare mode always checks the hash; when the golden PNG is there it also
counts the differing pixels and writes `<frame>.diff.png`.

    scripts/check-settings-frames [OUT_DIR]          # compare against this manifest
    scripts/check-settings-frames --record docs/test-baseline/settings-frames \
        --pngs-to /srv/scratch/claude-tmp/baseline/settings-frames       # re-record

The frames are bit-identical run to run on this machine's GPU and Mesa; on
another GPU set `NOVA_FRAME_TOLERANCE` (per-channel difference allowed).
