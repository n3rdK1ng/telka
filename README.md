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

A leading `~` means the home directory in `path`, `command` and every entry of `args`.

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

## Android TV

hearth can replace the home screen of an Android TV. Below the configured rows it shows all
installed apps, with their banner or icon, and the system settings.

![Home screen on Android](docs/android-home.png)

**Tested only on an arm64 phone emulator (API 34) at 1080p, never on a TV. The 32-bit ARM build has
been linked but never run, and Android 10 has not been tried.**

### Build

Needs the Android SDK with build-tools and platform 34, NDK 27.1.12297006, a JDK, Python 3, and
ninja (the SDK's CMake package has one).

```sh
rustup target add armv7-linux-androideabi aarch64-linux-android
cargo install cargo-apk2
android/build.sh armv7-linux-androideabi     # leave out the target for one APK with both ABIs
```

The result is `target/android/apk/hearth.apk`. The first build compiles Skia, which takes a few
minutes. It also creates `android/hearth.keystore`; keep that file, because Android accepts an
update only if it is signed with the same key.

`adb shell getprop ro.product.cpu.abilist` prints what a TV needs. Many have a 64-bit chip but a
32-bit system: `armeabi-v7a`.

### Install

`TV` is the device's address, e.g. `192.168.0.50:5555`.

```sh
adb -s $TV install -r target/android/apk/hearth.apk
adb -s $TV shell cmd package set-home-activity dev.hearth/.HearthActivity
```

Press Home. If the stock launcher still appears, disable it, but only after hearth has started
once and its Settings tile works. **Not tested; package names can differ between TVs.**

```sh
adb -s $TV shell pm disable-user --user 0 com.google.android.tvlauncher        # Android TV
adb -s $TV shell pm disable-user --user 0 com.google.android.apps.tv.launcherx # Google TV
```

To recover, enable it again. adb works without any launcher, so leave USB or network debugging on.

```sh
adb -s $TV shell pm enable com.google.android.tvlauncher
adb -s $TV shell pm enable com.google.android.apps.tv.launcherx
adb -s $TV uninstall dev.hearth
```

### Configure

Optional. The format is the same, plus a tile for an app:

```toml
[[section]]
name = "Favourites"

[[section.tile]]
kind = "app"
title = "VLC"
package = "org.videolan.vlc"

[[section.tile]]
kind = "library"
title = "Films"
path = "~/Movies"        # ~ is /storage/emulated/0; a USB drive is /storage/XXXX-XXXX
```

Start hearth once, so that its folder exists, then:

```sh
adb -s $TV push config.toml /sdcard/Android/data/dev.hearth/files/config.toml
adb -s $TV shell am force-stop dev.hearth
```

### Limits on Android

- `command` tiles show a message, and `[player]` is ignored.
- Videos open in an installed player such as VLC, which gets a content URI for that one file. It
  therefore does not find subtitle files next to the video.
- Libraries need the storage permission; hearth asks when one is first opened. On Android 10 it
  reads folders by path through legacy storage. From Android 11 only folders and media files are
  visible.
- Network shares are not supported.
- There are no tiles for HDMI inputs, no search and no recommendations.
- A changed icon appears after hearth restarts.
- Slint has only its Skia renderer on Android, which is most of the APK's size.

## Known limits

- Under KMS, holding a button does not repeat, because Slint's libinput backend does not repeat keys.
- Slint is licensed under GPLv3, a royalty-free license or a commercial one. Check that before
  distributing binaries.
