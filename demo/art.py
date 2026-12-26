"""Draws the banners and icons of the pretend TV into this folder: uv run --with pillow demo/art.py

They are plain coloured cards with the app's name, not the apps' own art.
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).parent
FONT = str(HERE.parent / "ui/fonts/Geist.ttf")

# Package, title, background, ink. A background of None makes a square icon of the given ink.
APPS = [
    ("org.smarttube.stable", "SmartTube", "#c4182a", "#ffffff"),
    ("com.spotify.tv.android", "Spotify", "#1db954", "#08130c"),
    ("com.fgl27.twitch", "SmartTV Twitch", "#6d3ddb", "#ffffff"),
    ("com.kick.mobile", "Kick", None, "#53fc18"),
    ("com.netflix.ninja", "Netflix", "#0b0b0c", "#e50914"),
    ("org.jellyfin.androidtv", "Jellyfin", "#10152c", "#8fb4ff"),
    ("com.wbd.stream", "HBO Max", "#0a1440", "#ffffff"),
    ("com.apple.atve.androidtv.appletv", "Apple TV", "#1c1c1e", "#ffffff"),
    ("com.google.android.youtube.tv", "YouTube", "#f4f4f5", "#18181b"),
    ("tv.twitch.android.app", "Twitch", "#9146ff", "#ffffff"),
    ("org.videolan.vlc", "VLC", "#f07c00", "#ffffff"),
    ("org.xbmc.kodi", "Kodi", "#1577a8", "#ffffff"),
    ("cz.ceskatelevize.ivysilani", "iVysílání", "#14305f", "#ffffff"),
    ("cz.voyo", "Voyo", "#1d1046", "#ff5fa2"),
    ("cz.o2.tv", "O2 TV", "#0a1e8c", "#ffffff"),
    ("com.plexapp.android", "Plex", "#1f2326", "#e5a00d"),
    ("com.google.android.videos", "Google TV", "#e8eaed", "#202124"),
    ("com.android.vending", "Play Store", "#0f5132", "#ffffff"),
    ("com.google.android.play.games", "Play Games", "#1b4d3e", "#a7f3d0"),
    ("com.smartdevice.livetv", "Live TV", None, "#38bdf8"),
    ("com.smartdevice.media", "Přehrávač médií z úložiště USB", None, "#f59e0b"),
    ("org.mozilla.tv.firefox", "Firefox", None, "#ff7139"),
    ("com.f1.tv", "F1 TV", "#a30500", "#ffffff"),
    ("com.maker.disclaimer", "Disclaimer", None, "#888888"),
    ("com.maker.tvcustomizer", "Customizer", None, "#888888"),
]
SCALE = 4


def rounded(size, radius, fill):
    card = Image.new("RGBA", (size[0] * SCALE, size[1] * SCALE), (0, 0, 0, 0))
    box = (0, 0, card.width - 1, card.height - 1)
    ImageDraw.Draw(card).rounded_rectangle(box, radius * SCALE, fill)
    return card


for package, title, background, ink in APPS:
    size = (320, 180) if background else (96, 96)
    card = rounded(size, 12 if background else 22, background or ink)
    draw = ImageDraw.Draw(card)
    text = title if background else title[0]
    font = ImageFont.truetype(FONT, 46 * SCALE if background else 56 * SCALE)
    font.set_variation_by_axes([700])
    while draw.textlength(text, font) > card.width * 0.82:
        font = font.font_variant(size=font.size - SCALE)
        font.set_variation_by_axes([700])
    centre = (card.width / 2, card.height / 2)
    draw.text(centre, text, ink if background else "#09090b", font, "mm")
    card.resize(size, Image.LANCZOS).save(HERE / f"{package}.png", optimize=True)
(HERE / "apps.txt").write_text("".join(f"{app[0]}\t{app[1]}\n" for app in APPS))
