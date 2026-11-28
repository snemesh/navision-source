# check-hitch

Коммит `f4b36bc1`, 2026-10-28 16:39, нагрузка 1.2 / 1.2 / 0.9, прогонов 3.

| сценарий | компоновщик hitch ms/s | reshaded Mp/кадр | кадры (late) | render avg ms | зонд hitch ms/s | зонд коммит→экран p50 / p95 ms |
|---|---|---|---|---|---|---|
| idle | 0.0 | 0.19 | 300 (0) | 1.1 | 0.0 | 16.43 / 16.63 |
| typing | 0.0 | 0.19 | 300 (0) | 1.02 | 0.0 | 16.41 / 16.68 |
| wheel | 0.0 | 1.69 | 300 (0) | 2.06 | 0.0 | 16.41 / 16.99 |
| smooth | 0.0 | 1.99 | 300 (0) | 2.06 | 0.0 | 16.52 / 16.94 |
| open-close | 0.0 | 3.08 | 300 (0) | 3.78 | 16.73 | 16.45 / 18.55 |
| minimize | 0.0 | 2.12 | 300 (0) | 2.32 | 3.34 | 16.42 / 18.18 |
| desk | 0.0 | 2.85 | 298 (0) | 2.57 | — | — / — |
| control | 0.0 | 2.05 | 300 (0) | 2.44 | 0.0 | 16.46 / 19.06 |
| electron | 0.0 | 1.81 | 300 (0) | 1.89 | 0.0 | 16.42 / 17.17 |
| focus | 0.0 | 1.87 | 300 (0) | 2.91 | 0.0 | 16.43 / 19.2 |
| dock-after-focus | 0.0 | 0.85 | 300 (0) | 1.51 | 0.0 | 16.47 / 17.5 |

Событие → экран: input_click_event_p50_ms 1.01, input_click_event_p95_ms 1.35, input_click_recv_p50_ms 0.45, input_click_recv_p95_ms 0.6, input_key_event_p50_ms 0.91, input_key_event_p95_ms 1.47, input_key_recv_p50_ms 0.45, input_key_recv_p95_ms 0.71, input_motion_event_p50_ms 25.59, input_motion_event_p95_ms 33.2, input_motion_recv_p50_ms 25.39, input_motion_recv_p95_ms 32.76

## Повторяемость

Ключевых чисел 58, повторились (разброс ≤ 20 % или ≤ порога единицы) — 49.

| метрика | значения | разброс |
|---|---|---|
| control.comp.hitch_ms_per_s | [0.0, 13.33, 0.0] | 300 % |
| control.probe.hitch_ms_per_s | [0.0, 13.38, 0.0] | 300 % |
| desk.comp.hitch_ms_per_s | [6.67, 0.0, 0.0] | 300 % |
| electron.comp.hitch_ms_per_s | [0.0, 0.0, 40.0] | 300 % |
| electron.probe.hitch_ms_per_s | [0.0, 0.0, 53.52] | 300 % |
| focus.probe.hitch_ms_per_s | [0.0, 0.0, 16.7] | 300 % |
| minimize.probe.hitch_ms_per_s | [3.34, 0.0, 10.02] | 225 % |
| open-close.comp.hitch_ms_per_s | [0.0, 6.67, 0.0] | 300 % |
| open-close.probe.hitch_ms_per_s | [16.76, 6.69, 16.73] | 75 % |

Хуже базы: нет
