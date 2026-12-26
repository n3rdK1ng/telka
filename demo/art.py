"""Draws the icons of the pretend TV into this folder: uv run --with pillow demo/art.py

They are plain coloured squares with a letter, not the apps' own art.
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
FONT = str(HERE.parent / "ui/fonts/Geist.ttf")

# Package, title, and colours of the icon. Apps without colours have a glyph in the interface.
APPS = [
    ("org.smarttube.stable", "SmartTube", None),
    ("com.spotify.tv.android", "Spotify", None),
    ("com.fgl27.twitch", "SmartTV Twitch", None),
    ("com.kick.mobile", "Kick", None),
    ("com.netflix.ninja", "Netflix", None),
    ("org.jellyfin.androidtv", "Jellyfin", None),
    ("com.wbd.stream", "HBO Max", None),
    ("com.apple.atve.androidtv.appletv", "Apple TV", None),
    ("com.google.android.youtube.tv", "YouTube", None),
    ("tv.twitch.android.app", "Twitch", None),
    ("org.videolan.vlc", "VLC", ("#f07c00", "#ffffff")),
    ("org.xbmc.kodi", "Kodi", ("#1577a8", "#ffffff")),
    ("cz.ceskatelevize.ivysilani", "iVysílání", ("#14305f", "#ffffff")),
    ("cz.voyo", "Voyo", ("#1d1046", "#ff5fa2")),
    ("cz.o2.tv", "O2 TV", ("#0a1e8c", "#ffffff")),
    ("com.plexapp.android", "Plex", ("#1f2326", "#e5a00d")),
    ("com.google.android.videos", "Google TV", ("#e8eaed", "#202124")),
    ("com.android.vending", "Play Store", ("#0f5132", "#ffffff")),
    ("com.google.android.play.games", "Play Games", ("#1b4d3e", "#a7f3d0")),
    ("com.smartdevice.livetv", "Live TV", ("#38bdf8", "#09090b")),
    ("com.smartdevice.media", "Přehrávač médií z úložiště USB", ("#f59e0b", "#09090b")),
    ("org.mozilla.tv.firefox", "Firefox", ("#ff7139", "#09090b")),
    ("com.f1.tv", "F1 TV", ("#a30500", "#ffffff")),
    ("com.mstar.netflixobserver", "Netflix Observer", ("#888888", "#09090b")),
    ("com.maker.disclaimer", "Disclaimer", ("#888888", "#09090b")),
    ("com.maker.tvcustomizer", "Customizer", ("#888888", "#09090b")),
]
SIZE, SCALE = 96, 4

for package, title, colours in APPS:
    if not colours:
        continue
    card = Image.new("RGBA", (SIZE * SCALE, SIZE * SCALE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(card)
    box = (0, 0, card.width - 1, card.height - 1)
    draw.rounded_rectangle(box, 22 * SCALE, colours[0])
    font = ImageFont.truetype(FONT, 56 * SCALE)
    font.set_variation_by_axes([700])
    draw.text((card.width / 2, card.height / 2), title[0], colours[1], font, "mm")
    card.resize((SIZE, SIZE), Image.LANCZOS).save(HERE / f"{package}.png", optimize=True)
(HERE / "apps.txt").write_text("".join(f"{app[0]}\t{app[1]}\n" for app in APPS))
