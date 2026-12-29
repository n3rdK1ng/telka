<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.svg">
    <img src="docs/brand/logo-light.svg" alt="telka" height="60">
  </picture>
</h1>

A TV launcher driven by a remote or keyboard: tiles that start programs, switch the TV's input or
browse folders of videos. It connects to nothing on the network; on Android TV it can be controlled,
and control the TV, from a phone on the same network. Written in Rust with [Slint](https://slint.dev); videos play in
[mpv](https://mpv.io), or on Android in telka itself.

![Home screen](docs/tv-home.png)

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

Under KMS only one program can own the screen. telka therefore closes its UI while a program or
video runs, then starts it again at the same place. `TELKA_HANDOFF=1` does the same in a window,
for testing.

## Configuration

`$XDG_CONFIG_HOME/telka/config.toml`, by default `~/.config/telka/config.toml`. Without one,
[`config.example.toml`](config.example.toml) applies.

```toml
[player]                 # optional
command = "mpv"
args = ["--hwdec=auto"]

[[section]]              # the first one has large tiles, the others small ones
name = "Apps"

[[section.tile]]
kind = "command"         # runs a program and waits for it
title = "Web"
command = "cage"
args = ["--", "chromium", "--kiosk", "https://example.com"]

[[section]]
name = "More"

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
2. `useradd -m tv`, then put the config in `/home/tv/.config/telka/config.toml`.
3. Copy the binary to `/usr/local/bin/telka` and [`deploy/telka.service`](deploy/telka.service)
   to `/etc/systemd/system/`.
4. `systemctl disable getty@tty1 && systemctl enable --now telka`.

`SLINT_DRM_OUTPUT` and `SLINT_DRM_MODE` choose the connector and mode; set either to `list` to
print the options.

**TV remote (HDMI-CEC).** Needs CEC hardware: a Raspberry Pi has it, most mini PCs need a USB
adapter. Install `v4l-utils`, then:

```sh
cec-ctl --playback
ir-keytable                                          # find the CEC device, e.g. rc0
ir-keytable -s rc0 -c -w deploy/cec-keymap.toml
```

The key map is required: the kernel's default sends codes for OK and Exit that telka cannot see.
Both commands must be repeated after a reboot.

## Android TV

telka can replace the home screen of an Android TV. The first section shows five large tiles per
line, the others four small ones. Well-known apps have a glyph; any other gets its first letter,
or its icon in gray in the grid behind "All apps". That grid holds the installed apps that are not
on the home screen, without entries such as setup wizards and disclaimers that TV makers list as
apps ([`src/catalog.rs`](src/catalog.rs)). The [phone remote](#phone-remote) can hide and pin apps
there.

| | |
| --- | --- |
| ![Home, a large tile focused](docs/tv-home.png) | ![Home, a small tile focused](docs/tv-more.png) |
| ![All apps](docs/tv-apps.png) | ![Folder browser](docs/tv-folder.png) |

These are from a desktop with a [pretend TV](demo/README.md).

**An earlier version ran on one TV with Android 10 and a 32-bit system, input switching included, but
without the phone remote and the video player. Those were tested only on arm64 emulators at 1080p.
Emulators decode in software, so speed and the formats a TV supports are unknown.**

### Videos

| | |
| --- | --- |
| ![A video with its bar](docs/android-player.png) | ![Sound and subtitles](docs/android-player-tracks.png) |

| Key | While a video plays |
| --- | --- |
| OK, Play/Pause | Pause or continue |
| Left, Right, Rewind, Fast-forward | Seek 10 seconds; hold to go faster and faster |
| Up, Down | Show the bar, then choose sound and subtitles |
| Back, Stop | Return to the folder |

The [phone remote](#phone-remote) does the same, and shows the position and the tracks.

telka remembers how far each file was played and offers to resume. The folder shows a progress
bar, or a check mark once 95 % has been seen.

![Resume](docs/android-player-resume.png)

Files are decoded by the device's own decoders through [Media3](https://developer.android.com/media/media3)
(ExoPlayer), so what plays depends on the TV. telka reads mkv, webm, mp4, m4v, mov and avi. Sound
that the TV cannot decode (often DTS) is marked in the menu. A film starts with the sound in the
TV's language, if it has one.

Subtitles may be in the file, or next to it as `Film.srt` or `Film.cs.srt`, in UTF-8 or
Windows-1250.

To use an installed player such as VLC instead, put `player = "external"` at the top of the
configuration. It gets a content URI for that one file, so it does not find subtitle files, and
nothing is remembered.

### Build

Needs the Android SDK with build-tools and platform 34, NDK 27.1.12297006, a JDK, Python 3, and
ninja (the SDK's CMake package has one). `android/java.sh` downloads Media3 (Apache License 2.0)
with pinned checksums.

```sh
rustup target add armv7-linux-androideabi aarch64-linux-android
cargo install cargo-apk2
android/build.sh armv7-linux-androideabi     # leave out the target for one APK with both ABIs
```

The result is `target/android/apk/telka.apk`. The first build compiles Skia, which takes a few
minutes. It also creates `android/telka.keystore`; keep that file, because Android accepts an
update only if it is signed with the same key.

`adb shell getprop ro.product.cpu.abilist` prints what a TV needs. Many have a 64-bit chip but a
32-bit system: `armeabi-v7a`.

### Install

`TV` is the device's address, e.g. `192.168.0.50:5555`.

```sh
adb -s $TV install -r target/android/apk/telka.apk
adb -s $TV shell am start -n dev.telka/.TelkaActivity
```

Then check that its Settings tile works, and disable the stock launcher so that the Home button
opens telka:

```sh
adb -s $TV shell pm disable-user --user 0 com.google.android.tvlauncher        # Android TV
adb -s $TV shell pm disable-user --user 0 com.google.android.apps.tv.launcherx # Google TV
```

`cmd package set-home-activity` is not enough: on the TV above it reports success, yet the stock
launcher stays. The launcher's package can differ; this prints the current one:

```sh
adb -s $TV shell cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.HOME
```

To recover, enable it again. adb works without any launcher, so leave USB or network debugging on.

```sh
adb -s $TV shell pm enable com.google.android.tvlauncher
adb -s $TV shell pm enable com.google.android.apps.tv.launcherx
adb -s $TV uninstall dev.telka
```

### Configure

Optional. Without a config, telka shows whichever well-known apps the TV has
([`android/config.default.toml`](android/config.default.toml)). [`config.tv.toml`](config.tv.toml)
is a complete example for one TV. The format is the same as above, plus these tiles:

```toml
[[section]]
name = "Favourites"

[[section.tile]]
kind = "input"           # switches the TV to an input
title = "PlayStation 5"
input = "com.example.tvinput/.HdmiService/HDMI100004"   # optional
port = 1                 # optional

[[section.tile]]
kind = "app"
title = "VLC"
package = "org.videolan.vlc"

[[section]]
name = "More"

[[section.tile]]
kind = "settings"        # the system settings; `title` is optional

[[section.tile]]
kind = "apps"            # the grid of all other apps; `title` is optional

[[section.tile]]
kind = "library"
title = "Films"
path = "~/Movies"        # ~ is /storage/emulated/0; a USB drive is /storage/XXXX-XXXX
```

- An `input` tile opens the input with that Android ID, else the one that the TV labels like
  `title`, else HDMI port number `port`. `adb shell dumpsys tv_input` lists the IDs.
- An app or input that the TV does not have is dimmed. `hide_missing = true` at the top of the file
  leaves it out instead.
- If a config has no `settings` or `apps` tile, telka adds it in a last row, so that both can
  always be reached.

These go above the first `[[section]]`:

```toml
hidden = ["com.example.demo"]   # leaves apps out of "All apps"

[remote]                        # the phone remote; everything is optional
enabled = true
port = 8080
address = "http://telka.local:8080"   # shown on the TV, also as a QR code; else its IP address
hosts = ["telka.local"]                # names under which the page may be opened
youtube_app = "org.smarttube.stable"
twitch_app = "tv.twitch.android.app"
input_app = "com.smartdevice.livetv"   # shows inputs, for tiles too; else the TV's own app does
system_relay = "192.168.0.2:6466"      # see "Other apps" below; without it telka connects directly
```

An app with a tile is on the home screen even if it is in `hidden`, and is not repeated in "All
apps". What the phone remote hides, shows or pins wins over `hidden`.

Start telka once, so that its folder exists, then:

```sh
adb -s $TV push config.toml /sdcard/Android/data/dev.telka/files/config.toml
adb -s $TV shell am force-stop dev.telka
```

### Phone remote

![Remote](docs/remote.png) ![Apps](docs/remote-apps.png) ![The TV is off](docs/remote-off.png)

telka serves a web page to phones on the same network: a D-pad and a keyboard, app and HDMI
input switching, power, YouTube and Twitch links, volume, and control of whatever is playing. "Arrange"
hides apps from "All apps" and pins them to its start; the home screen follows the config. The first
pinned apps and a console are also one tap away on the remote, whose D-pad can become a pad to swipe on. Until the
first phone is paired, the home screen shows the address, e.g. `http://192.168.0.50:8080`, and a QR
code of it. Open it and type the code that appears on the TV. "Add to Home Screen" makes it look
like an app.

![Pairing](docs/remote-pairing.png)

The page opens by the TV's IP address, by the names in `hosts` (`telka.local` unless you set others)
and by the one in `address`; any other name is refused. telka does not announce a name itself:
something in the network has to point it at the TV, or at a reverse proxy. A proxy must have a
private address and pass on the `Host` header as the browser sent it, port included. If it adds
HTTPS, `X-Forwarded-Proto: https` makes the cookie `Secure`. Each name is paired on its own, because
browsers keep cookies per name.

**Other apps.** Android lets no app press keys in another, but the TV's own "Android TV Remote
Service", which Google's phone remote uses, can. telka connects to it from the TV itself. Press
"Connect" under "Control other apps" on the phone, and type the code that the TV then shows. This is
needed once, for all phones. From then on:

- The pad, Back and Home go to whatever app is on screen. Hold OK or Back for a long press. While
  telka is on screen, they move telka directly, as before.
- The keyboard button opens a field whose text appears on the TV while you type. The button has a dot
  when the TV reports a text field. Not every app reports one, so it can always be tried.
- The volume buttons act like those of the TV's own remote, which matters for sound over HDMI.
- An app that does not tell Android what it plays gets the media keys, rewind and fast-forward too.
- The power button turns the TV off.

telka is connected to the service only while a phone has the page open, and for a minute after. Some TVs offer to use
the phone's keyboard instead of their own for as long as a remote is connected.

On some TVs the service accepts pairing from the TV itself but refuses every command connection that
does not come from another device. Then run a plain TCP relay on one, forwarding to port 6466 of the TV,
and set `system_relay` to its `host:port`. Commands then go only through it. It sees only encrypted
bytes, and telka still checks the key of the TV behind it. Pairing never leaves the TV.

telka talks only to this service, on ports 6467 (pairing) and 6466 or the relay's. It remembers the
service's public key when pairing, and connects to no other later. If the service gets a new key, for
example because its data was cleared, the page asks to connect again.

**Behind other apps.** Android kills apps in the background when memory runs out, which on a TV is
often. A foreground service keeps telka, and so the page, running behind the app on screen. If Android
kills telka all the same, the page is back once telka is opened.

**Turning the TV on.** This works if the TV stays on the network while it is off; the setting for that
is often called "Fast Boot" or "Quick Start". It then only sleeps, and the page says "The TV is off"
and offers to turn it on. telka tries, in this order, the power key through the TV's remote service if
that is connected, a wake lock like that of an alarm clock, and a window that turns the screen on. The
last one needs the first permission below. If the page is unreachable after the TV has been off for a
while, Android's Doze may have cut telka off from the network. This exempts it:

```sh
adb -s $TV shell dumpsys deviceidle whitelist +dev.telka
```

Two permissions can only be granted over adb, once:

```sh
# Open apps, links and inputs, or return to telka, while another app is on screen (Android 10+)
adb -s $TV shell appops set dev.telka SYSTEM_ALERT_WINDOW allow
# See and seek what is playing. Without it only play, pause, stop and skip work.
adb -s $TV shell cmd notification allow_listener dev.telka/.MediaListener
```

Android 10 and older refuse the second one on devices that call themselves low on memory
(`adb -s $TV shell getprop ro.config.low_ram` prints `true`).

**Security.** The server answers only private addresses, and only paired phones get past the
pairing page. Behind a reverse proxy, only the proxy can check who is asking. A code is valid for
two minutes; five wrong ones block pairing for a minute. Pages from other origins are refused. The
connection is plain HTTP, so anyone able to read the traffic in your network could copy a phone's
token, or read what is typed on it, passwords included. The INTERNET permission is used for this
server and for the TV's own remote service only. Clearing telka's data forgets all phones, and the
pairing with that service.

**Pictures.** Next to what is playing, the page shows the picture that its app gives Android. If that
is only an address on the internet (HTTPS, no IP address or local name), or the id of a YouTube video, the phone loads the picture from there; the
TV downloads nothing. Otherwise the app's icon is shown. `adb logcat -s telka` lists what each app offers.

**The page** is in [`web/`](web): TypeScript, [Preact](https://preactjs.com) with signals,
[Tailwind CSS](https://tailwindcss.com) and [Lucide](https://lucide.dev) icons. telka is built with what is in
`web/dist`, so Rust alone is enough unless the page changes. To change it, with [Bun](https://bun.sh):

```sh
cd web && bun install
bun dev                              # with a pretend TV; /?tv=asleep and others are in dev/tv.ts
TV=http://192.168.0.50:8080 bun dev  # with a real one, paired once more; add --host to open it on a phone
bun run check                        # types, lint, tests, and the build into web/dist
```

**API.** JSON over HTTP, with the cookie from pairing or `Authorization: Bearer <token>`. An error
is `{"error": "message for the user"}` with a 4xx or 5xx status.

| Endpoint | Body or answer |
| --- | --- |
| `POST /api/pair/start` | Shows a code on the TV |
| `POST /api/pair` | `{"code": "123456"}`, answers `{"token"}` |
| `POST /api/unpair` | Forgets this phone |
| `GET /api/state` | What is playing, volume, permissions, whether telka is on screen, and `power` as below |
| `GET /api/events` | The same as server-sent events, whenever it changes; an event `alive` every 20 seconds |
| `POST /api/key` | `{"key"}`: up, down, left, right, ok, back, home; `"repeat": true` while it is held. In other apps `"hold": "start"`, then `"end"`, for a long press |
| `POST /api/text` | `{"delete", "text", "enter"}`, all optional: deletes so many characters, inserts text, presses Enter; in other apps only |
| `GET /api/power` | `{"state"}`: on or asleep, as Android itself reports it |
| `POST /api/power` | `{"on"}`. Answers once the TV has changed, or after some seconds: `{"state", "via", "ignored"}`. `via` is what did it: system, lock, activity or `null`. For two seconds after a change, a request for the opposite is `ignored`. 409 if the TV cannot be woken, or not be turned off |
| `POST /api/system/pair/start` | Makes the TV's remote service show its code |
| `POST /api/system/pair`, `POST /api/system/pair/cancel` | `{"code": "12AB34"}`; takes the code off the screen |
| `POST /api/front` | Brings telka to the front |
| `GET /api/apps`, `GET /api/apps/icon?package=` | All apps, with `hidden`, `pinned` and `home`; a PNG |
| `POST /api/apps/launch` | `{"package"}` |
| `POST /api/apps/hide` | `{"package", "hidden"}`; 409 for an app on the home screen |
| `POST /api/apps/pin` | `{"pinned": ["package", …]}`, the apps to put first |
| `GET /api/inputs`, `POST /api/inputs/switch` | HDMI and CEC inputs; `{"id"}` |
| `POST /api/open` | `{"url"}`, a YouTube or Twitch link |
| `POST /api/media` | `{"action"}`: play, pause, toggle, next, previous, stop, rewind, forward, seek with `position` in ms |
| `GET /api/media/art` | Cover of what is playing, if its app supplies one. `media.art` in the state lists all addresses to try, best first |
| `POST /api/volume` | `{"action"}`: up, down, mute |
| `GET /api/player` | The video open in telka: title, position, duration and tracks, or `null` |
| `POST /api/player` | `{"action"}`: play, pause, toggle, stop, seek with `position` in ms, track with `id` |

To work on the page without a TV: `cargo test demo -- --ignored --nocapture`, with
`TELKA_DEMO_OTHER_APP=1` to see it while another app is on screen, or `TELKA_DEMO_ASLEEP=1` while the TV
is off. `android/test.sh` tests the TLS
connection to the remote service.

**Tested on an Android 10 phone emulator. HDMI and CEC inputs have never been switched from the
phone, because an emulator has none; it uses the same code as the `input` tile. Turning the TV on was tested on an Android 14 phone
emulator, not yet on a TV.** `adb logcat -s
telka` lists the inputs a TV reports whenever telka comes to the front.

### Limits on Android

- `command` tiles show a message, and a `[player]` table is ignored.
- Styled (ASS) subtitles are shown as plain text.
- A video stays paused after the TV wakes up or another app was in front.
- Libraries need the storage permission; telka asks when one is first opened. On Android 10 it
  reads folders by path through legacy storage. From Android 11 only folders and media files are
  visible.
- Network shares are not supported.
- The phone remote controls other apps, and turns the TV off, only on devices with the Android TV Remote
  Service. It cannot turn on a TV that leaves the network when it is off.
- There is no search and there are no recommendations.
- Port numbers are a guess from the order of the TV's input IDs. Set `input` if it picks the wrong
  one.
- A changed icon appears after telka restarts.
- Opening a console's input may not wake the console from standby.
- Slint has only its Skia renderer on Android, which is most of the APK's size.

## Known limits

- The interface is in English, the date included.
- Under KMS, holding a button does not repeat, because Slint's libinput backend does not repeat keys.
- The fonts are Geist and Geist Mono under the [SIL Open Font License](ui/fonts/OFL.txt), cut down
  to Latin letters (65 KB). Other scripts fall back to a system font. The brands' marks come from
  [Simple Icons](https://simpleicons.org) (CC0); the trademarks belong to their owners.
- The protocol of the Android TV Remote Service is not documented by Google. telka's own
  implementation follows the message definitions and the behaviour of
  [androidtvremote2](https://github.com/tronikos/androidtvremote2) (Apache License 2.0). Its
  `polo.proto` comes from Google's
  [google-tv-pairing-protocol](https://android.googlesource.com/platform/external/google-tv-pairing-protocol/)
  (Apache License 2.0), its `remotemessage.proto` from
  [androidtv-remote](https://github.com/louis49/androidtv-remote) (MIT). No code of these is
  included.

## License

telka is free software under the [GNU General Public License, version 3](LICENSE) only. It uses
[Slint](https://slint.dev) under the same license.
