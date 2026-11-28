# check-hitch

Коммит `f4b36bc1`, 2026-10-28 16:53, нагрузка 3.2 / 2.6 / 1.8, прогонов 3.

| сценарий | компоновщик hitch ms/s | reshaded Mp/кадр | кадры (late) | render avg ms | зонд hitch ms/s | зонд коммит→экран p50 / p95 ms |
|---|---|---|---|---|---|---|
| idle | 0.0 | 0.19 | 300 (0) | 1.17 | 0.0 | 16.41 / 17.11 |
| typing | 0.0 | 0.19 | 300 (0) | 1.05 | 0.0 | 16.35 / 17.02 |
| wheel | 0.0 | 1.71 | 300 (0) | 1.97 | 0.0 | 16.47 / 17.43 |
| smooth | 0.0 | 2.0 | 300 (0) | 1.85 | 0.0 | 16.48 / 17.22 |
| open-close | 0.0 | 3.19 | 299 (0) | 3.01 | 6.69 | 16.39 / 17.55 |
| minimize | 0.0 | 2.12 | 300 (0) | 2.26 | 0.0 | 16.41 / 17.91 |
| desk | 0.0 | 2.83 | 298 (0) | 2.46 | — | — / — |
| control | 0.0 | 2.03 | 300 (0) | 2.47 | 0.0 | 16.46 / 19.02 |
| electron | 0.0 | 1.83 | 300 (0) | 1.51 | 0.0 | 16.45 / 17.1 |
| focus | 0.0 | 1.87 | 300 (0) | 2.77 | 0.0 | 16.44 / 17.77 |
| dock-after-focus | 0.0 | 0.83 | 300 (0) | 1.59 | 0.0 | 16.52 / 17.57 |

Событие → экран: input_click_event_p50_ms 1.56, input_click_event_p95_ms 2.11, input_click_recv_p50_ms 0.71, input_click_recv_p95_ms 1.27, input_key_event_p50_ms 1.1, input_key_event_p95_ms 1.51, input_key_recv_p50_ms 0.57, input_key_recv_p95_ms 0.81, input_motion_event_p50_ms 26.13, input_motion_event_p95_ms 33.45, input_motion_recv_p50_ms 25.63, input_motion_recv_p95_ms 32.88

## Повторяемость

Ключевых чисел 58, повторились (разброс ≤ 20 % или ≤ порога единицы) — 49.

| метрика | значения | разброс |
|---|---|---|
| desk.comp.hitch_ms_per_s | [0.0, 6.67, 0.0] | 300 % |
| focus.probe.hitch_ms_per_s | [0.0, 0.0, 13.36] | 300 % |
| idle.probe.hitch_ms_per_s | [0.0, 6.68, 0.0] | 300 % |
| input.input_click_event_p50_ms | [1.04, 1.78, 1.56] | 51 % |
| input.input_click_event_p95_ms | [1.42, 2.77, 2.11] | 64 % |
| input.input_key_event_p95_ms | [1.51, 1.45, 1.98] | 32 % |
| minimize.probe.hitch_ms_per_s | [0.0, 0.0, 16.71] | 300 % |
| open-close.comp.hitch_ms_per_s | [0.0, 0.0, 6.67] | 300 % |
| open-close.probe.hitch_ms_per_s | [0.0, 6.69, 23.43] | 233 % |

## Против базы

Хуже — больше базы на 20 % и на порог единицы. Совпали с базой (в пределах 20 % или порога единицы, в обе стороны): 55 из 58.

| метрика | база | сейчас | |
|---|---|---|---|
| control.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| control.comp.reshaded_mp | 2.05 | 2.03 |  |
| control.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| control.probe.latency_p50_ms | 16.46 | 16.46 |  |
| control.probe.latency_p95_ms | 19.06 | 19.02 |  |
| desk.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| desk.comp.reshaded_mp | 2.85 | 2.83 |  |
| dock-after-focus.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| dock-after-focus.comp.reshaded_mp | 0.85 | 0.83 |  |
| dock-after-focus.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| dock-after-focus.probe.latency_p50_ms | 16.47 | 16.52 |  |
| dock-after-focus.probe.latency_p95_ms | 17.5 | 17.57 |  |
| electron.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| electron.comp.reshaded_mp | 1.81 | 1.83 |  |
| electron.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| electron.probe.latency_p50_ms | 16.42 | 16.45 |  |
| electron.probe.latency_p95_ms | 17.17 | 17.1 |  |
| focus.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| focus.comp.reshaded_mp | 1.87 | 1.87 |  |
| focus.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| focus.probe.latency_p50_ms | 16.43 | 16.44 |  |
| focus.probe.latency_p95_ms | 19.2 | 17.77 |  |
| idle.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| idle.comp.reshaded_mp | 0.19 | 0.19 |  |
| idle.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| idle.probe.latency_p50_ms | 16.43 | 16.41 |  |
| idle.probe.latency_p95_ms | 16.63 | 17.11 |  |
| input.input_click_event_p50_ms | 1.01 | 1.56 | хуже |
| input.input_click_event_p95_ms | 1.35 | 2.11 | хуже |
| input.input_key_event_p50_ms | 0.91 | 1.1 |  |
| input.input_key_event_p95_ms | 1.47 | 1.51 |  |
| input.input_motion_event_p50_ms | 25.59 | 26.13 |  |
| input.input_motion_event_p95_ms | 33.2 | 33.45 |  |
| minimize.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| minimize.comp.reshaded_mp | 2.12 | 2.12 |  |
| minimize.probe.hitch_ms_per_s | 3.34 | 0.0 |  |
| minimize.probe.latency_p50_ms | 16.42 | 16.41 |  |
| minimize.probe.latency_p95_ms | 18.18 | 17.91 |  |
| open-close.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| open-close.comp.reshaded_mp | 3.08 | 3.19 |  |
| open-close.probe.hitch_ms_per_s | 16.73 | 6.69 |  |
| open-close.probe.latency_p50_ms | 16.45 | 16.39 |  |
| open-close.probe.latency_p95_ms | 18.55 | 17.55 |  |
| smooth.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| smooth.comp.reshaded_mp | 1.99 | 2.0 |  |
| smooth.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| smooth.probe.latency_p50_ms | 16.52 | 16.48 |  |
| smooth.probe.latency_p95_ms | 16.94 | 17.22 |  |
| typing.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| typing.comp.reshaded_mp | 0.19 | 0.19 |  |
| typing.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| typing.probe.latency_p50_ms | 16.41 | 16.35 |  |
| typing.probe.latency_p95_ms | 16.68 | 17.02 |  |
| wheel.comp.hitch_ms_per_s | 0.0 | 0.0 |  |
| wheel.comp.reshaded_mp | 1.69 | 1.71 |  |
| wheel.probe.hitch_ms_per_s | 0.0 | 0.0 |  |
| wheel.probe.latency_p50_ms | 16.41 | 16.47 |  |
| wheel.probe.latency_p95_ms | 16.99 | 17.43 |  |

Хуже базы: input.input_click_event_p50_ms, input.input_click_event_p95_ms
