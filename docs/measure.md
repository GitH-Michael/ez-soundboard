# Measuring the resource targets

Moved from AGENTS.md "Run and test" (2026-11-27). Commands run from the checkout root.

- Measure the spec's resource targets (slow, ~4 min; release build first, needs the container rebuilt with
  strace): `scripts/dev.sh scripts/measure.sh` generates 200 sounds and, under a headless PipeWire,
  prints the first start-to-window and a second (warm) one, memory (with the OpenGL driver's and the heap's
  share) and idle CPU over 60 s open and hidden to a stand-in tray, click / hotkey / command to the first sound
  a call app recording the mic hears (8 rounds each, the slowest judged, each slow round with the pages it read
  from disk), CPU while 4 sounds play, process count and network sockets (sampled, and every `socket()` under
  strace); then each target with PASS or FAIL and, for a FAIL, its cause. Exit 0 all pass, 3 one fails, 1 the
  measuring broke. Shorter: `scripts/dev.sh env MEASURE_IDLE_SECONDS=10 MEASURE_HIDDEN_SECONDS=10
  MEASURE_PLAYING_SECONDS=5 MEASURE_ROUNDS=4 scripts/measure.sh`. In the container the window draws with Mesa's
  software OpenGL (llvmpipe), so memory there includes ~73 MB of that driver; the first start reads the program
  and the driver from a cold disk (seconds on a hard disk), the warm start shows the program's own time. A
  desktop's numbers are an owner job. `scripts/dev.sh scripts/check-window-wait.sh` (fast) checks that the
  start timing sees a window within 30 ms of its coming.

## Timing under load

`scripts/dev.sh scripts/load-loop.sh <runs> <busy loops> <cargo test args...>`, for example
`scripts/dev.sh scripts/load-loop.sh 20 24 -p ez-soundboard --test virtual_mic`, runs a test again and again
beside busy loops, to catch the timing failures a busy machine brings out. It builds once, starts the busy
loops (two per core is a load average around 30 on a 12-thread machine), then runs the test `<runs>` times,
each in a fresh `scripts/pipewire-session.sh`. It prints one line per run and the output of each failed run,
and exits 1 if any run failed.
