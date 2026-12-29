"""Draws the README's Raspberry Pi 4 comparison: docs/charts/pi4-compare-{light,dark}.svg

Run from the repository root: python tools/readme-charts/pi_compare.py
The same numbers and style as stepstreamgame.com/benchmarks (src/benchmarks.js of the website): change both.
One chart: each game has a row for every kind of background. The whole bar is the average and the strong part is the 1% low.
At the right is the RAM: how much less memory was free in the song than before the game started.
"""
from pathlib import Path

NO_VISUALIZER = "N/A, has no visualizer"
# game: [(what is behind the arrows, (average fps, 1% low, MB of RAM) or why there is no result), ...], no frame limit, each game at its best
GAMES = {
    "StepStream": [("Picture", (161.7, 73.6, 215)), ("Video", (126.2, 52.6, 377)), ("Visualizer", (149.8, 60.8, 193))],
    "OutFox": [("Picture", (49.7, 33.3, 1217)), ("Video", (39.8, 23.1, 1256)), ("Visualizer", NO_VISUALIZER)],
    "ITGmania": [("Picture", (50.2, 36.8, 177)), ("Video", (27.4, 23.6, 284)), ("Visualizer", NO_VISUALIZER)],
    "StepMania": [("Picture", (48.8, 37.1, 202)), ("Video", "N/A, ran out of memory"), ("Visualizer", NO_VISUALIZER)],
}
# per game: (1% low, the rest up to the average). The rest is dark on both pages, for light numbers.
COLORS = dict(StepStream=("#ec008c", "#63003b"), OutFox=("#3f97f5", "#1a3f67"), ITGmania=("#ef6322", "#642a0e"), StepMania=("#e6b800", "#614d00"))
THEMES = {
    "light": dict(bg="#ffffff", edge="#e7e7e7", ink="#191919", soft="#666666"),
    "dark": dict(bg="#191919", edge="#303030", ink="#efefef", soft="#a8a8a8"),
}
W, BAR, ROW, GROUP, LEFT, X0, TOP = 960, 30, 36, 16, 32, 226, 104
RAM = 88  # the column at the right
PX = (W - LEFT - RAM - X0) / max(r[0] for rows in GAMES.values() for _, r in rows if isinstance(r, tuple))  # pixels per fps


def whole(v):
    return int(v + .5)


def text(x, y, s, fill, size=15, weight=400, anchor="start", more=""):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}"{more}>{s}</text>'


def number(x, y, before, value, after, fill, anchor="start"):
    small = lambda words: f'<tspan font-size="13" font-weight="500">{words}</tspan>'
    return text(x, y, small(before) + str(whole(value)) + small(after), fill, 18, 600, anchor)


def draw(name, t):
    title = "Frame rate in a song on a Raspberry Pi 4"
    said = ". ".join(f"{g}: " + "; ".join(f"{k.lower()} " + (f"{whole(r[0])}, 1% low {whole(r[1])}, {r[2]} MB of RAM" if isinstance(r, tuple) else r)
                                          for k, r in rows) for g, rows in GAMES.items())
    y, bars = TOP, [text(W - LEFT, TOP - 8, "RAM", t["soft"], 14, 400, "end")]
    for game, rows in GAMES.items():
        bars.append(text(LEFT, y + 20, game, t["ink"], 16, 800 if game == "StepStream" else 600))
        for kind, result in rows:
            bars.append(text(X0 - 92, y + 20, kind, t["soft"], 15))
            if isinstance(result, tuple):
                average, low = (v * PX for v in result[:2])
                strong, rest = COLORS[game]
                bars += [f'<rect x="{X0}" y="{y}" width="{w:.1f}" height="{BAR}" rx="4" fill="{c}"/>' for w, c in ((average, rest), (low, strong))]
                bars.append(number(X0 + 10, y + 21, "1% ", result[1], "", "#fff" if game == "StepStream" else "#111"))
                # The average is in the darker part where it has room, otherwise behind the bar.
                inside = average - low > 110
                bars.append(number(X0 + average + (-10 if inside else 8), y + 21, "AVG ", result[0], " FPS", "#fff" if inside else t["ink"], "end" if inside else "start"))
                bars.append(text(W - LEFT, y + 20, f"{result[2]:,} MB", t["ink"], 15, 400, "end"))
            else:
                bars.append(text(X0, y + 20, result, t["soft"], 15))
            y += ROW
        y += GROUP
    y -= GROUP
    h = y + 46
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {h}" width="{W}" height="{h}" role="img" '
         f'aria-label="{title} at 1920x1080, no frame limit, the other games with their fastest settings. {said}." '
         'font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif">',
         f'<rect x=".5" y=".5" width="{W - 1}" height="{h - 1}" rx="12" fill="{t["bg"]}" stroke="{t["edge"]}"/>',
         text(LEFT, 48, "Raspberry Pi 4", t["ink"], 24, 700),
         text(LEFT, 74, "4 GB of RAM, overclocked to 2.1 GHz (graphics 750 MHz), Batocera 43.1. Frames per second in a song.", t["soft"], 15),
         *bars,
         text(LEFT, y + 24, "* Tested at 1080p with no fps limit. Leave VSync on when you play. 4K is too much for a Pi 4, so Batocera switches to 1080p.", t["soft"], 13), "</svg>"]
    out = Path(__file__).resolve().parents[2] / "docs" / "charts" / f"pi4-compare-{name}.svg"
    out.write_text("".join(s) + "\n", encoding="utf-8", newline="\n")


for name, theme in THEMES.items():
    draw(name, theme)
