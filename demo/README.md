# Demo

A pretend TV for working on the interface on a desktop. Debug builds only.

```sh
mkdir -p /tmp/hearth-demo/hearth && cp config.tv.toml /tmp/hearth-demo/hearth/config.toml
XDG_CONFIG_HOME=/tmp/hearth-demo HEARTH_DEMO=demo cargo run
```

`apps.txt` lists the installed apps and the PNG files are their banners or icons, drawn by
`art.py`. They are not the apps' own art.

`HEARTH_DEMO_KEYS` presses keys by itself and takes screenshots, for example
`"1500 right right 300 home.ppm quit"`; see `src/demo.rs`. To get 1920x1080 on a Mac, with the
renderer that Android uses:

```sh
SLINT_SCALE_FACTOR=1.5 SLINT_BACKEND=winit-skia cargo run --features slint/renderer-skia
```
