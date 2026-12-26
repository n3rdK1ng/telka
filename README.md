# hearth

A TV launcher driven by a remote or keyboard: rows of tiles that start programs or browse
folders of videos. It sends nothing over the network. Written in Rust with [Slint](https://slint.dev);
videos play in [mpv](https://mpv.io).

![Home screen](docs/home.png)

| Key | Action |
| --- | --- |
| Arrows | Move. In a folder, Left and Right skip a page |
| Enter | Open or play |
| Escape, Backspace | Go back, or stop the video |
| Home | Home screen |

In mpv, Enter pauses and the arrows seek.

## Run on macOS

```sh
brew install mpv
cargo run
```

Rust 1.95 or newer is needed; `rust-toolchain.toml` picks a suitable version.

## Build for Linux

In a window under X11 or Wayland, `cargo run` works as on macOS. To draw straight to the screen
through DRM/KMS, without a desktop:

```sh
sudo apt install build-essential pkg-config libfontconfig-dev libinput-dev libudev-dev libxkbcommon-dev libgbm-dev
cargo build --release --no-default-features --features linuxkms
```

**The Linux builds have been type-checked but not linked or run, and KMS has not been tried on
hardware.**

Under KMS only one program can own the screen. hearth therefore closes its UI while a program or
video runs, then starts it again at the same place. `HEARTH_HANDOFF=1` does the same in a window,
for testing.

## Configuration

`$XDG_CONFIG_HOME/hearth/config.toml`, by default `~/.config/hearth/config.toml`. Without one,
[`config.example.toml`](config.example.toml) applies.

```toml
[player]                 # optional
command = "mpv"
args = ["--hwdec=auto"]

[[section]]              # one row
name = "Apps"

[[section.tile]]
kind = "command"         # runs a program and waits for it
title = "Web"
command = "cage"
args = ["--", "chromium", "--kiosk", "https://example.com"]

[[section]]
name = "Library"

[[section.tile]]
kind = "library"         # browses folders, mkv, mp4, avi, mov, webm and m4v
title = "Films"
path = "~/Videos"
```

A command must keep running until its program closes; one that returns at once, like `open` on
macOS, brings the launcher straight back.

## Deploying on a box

Not yet tested on hardware. On a minimal Debian or similar, without a desktop:

1. `apt install mpv fonts-dejavu-core libinput10 libxkbcommon0 xkb-data libfontconfig1 libgbm1 libegl1 libgles2 libgl1-mesa-dri`,
   plus `cage chromium` for web tiles.
2. `useradd -m tv`, then put the config in `/home/tv/.config/hearth/config.toml`.
3. Copy the binary to `/usr/local/bin/hearth` and [`deploy/hearth.service`](deploy/hearth.service)
   to `/etc/systemd/system/`.
4. `systemctl disable getty@tty1 && systemctl enable --now hearth`.

`SLINT_DRM_OUTPUT` and `SLINT_DRM_MODE` choose the connector and mode; set either to `list` to
print the options.

**TV remote (HDMI-CEC).** Needs CEC hardware: a Raspberry Pi has it, most mini PCs need a USB
adapter. Install `v4l-utils`, then:

```sh
cec-ctl --playback
ir-keytable                                          # find the CEC device, e.g. rc0
ir-keytable -s rc0 -c -w deploy/cec-keymap.toml
```

The key map is required: the kernel's default sends codes for OK and Exit that hearth cannot see.
Both commands must be repeated after a reboot.

## Known limits

- Under KMS, holding a button does not repeat, because Slint's libinput backend does not repeat keys.
- Slint is licensed under GPLv3, a royalty-free license or a commercial one. Check that before
  distributing binaries.
