"""Draws the README's Raspberry Pi 4 comparison: docs/charts/pi4-compare-{light,dark}.svg

Run from the repository root: python tools/readme-charts/pi_compare.py
The same numbers and style as stepstreamgame.com/benchmarks (src/benchmarks.js of the website): change both.
One chart: each game has a row for every kind of background. The whole bar is the average and the strong part is the 1% low.
"""
from pathlib import Path

NO_VISUALIZER = "N/A, has no visualizer"
# game: [(what is behind the arrows, (average fps, 1% low) or why there is no result), ...], no frame limit, each game at its best
GAMES = {
    "StepStream": [("Picture", (161.7, 73.6)), ("Video", (126.2, 52.6)), ("Visualizer", (149.8, 60.8))],
    "OutFox": [("Picture", (49.7, 33.3)), ("Video", (39.8, 23.1)), ("Visualizer", NO_VISUALIZER)],
    "ITGmania": [("Picture", (50.2, 36.8)), ("Video", (27.4, 23.6)), ("Visualizer", NO_VISUALIZER)],
    "StepMania": [("Picture", (48.8, 37.1)), ("Video", "N/A, ran out of memory"), ("Visualizer", NO_VISUALIZER)],
}
# per game: (1% low, the rest up to the average). White numbers with a dark edge lie on both, so the rest is dark on both pages.
COLORS = dict(StepStream=("#ec008c", "#63003b"), OutFox=("#3f97f5", "#1a3f67"), ITGmania=("#ef6322", "#642a0e"), StepMania=("#e6b800", "#614d00"))
THEMES = {
    "light": dict(bg="#ffffff", edge="#e7e7e7", ink="#191919", soft="#666666"),
    "dark": dict(bg="#191919", edge="#303030", ink="#efefef", soft="#a8a8a8"),
}
W, BAR, ROW, GROUP, LEFT, X0, TOP = 960, 30, 36, 16, 32, 226, 104
PX = (W - LEFT - X0) / max(r[0] for rows in GAMES.values() for _, r in rows if isinstance(r, tuple))  # pixels per fps


def whole(v):
    return int(v + .5)


def text(x, y, s, fill, size=15, weight=400, anchor="start", more=""):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}"{more}>{s}</text>'


def number(x, y, caption, value, size, anchor="start"):
    edge = ' stroke="#000" stroke-opacity=".75" stroke-width="3.5" stroke-linejoin="round" paint-order="stroke"'
    return text(x, y, (f'<tspan font-size="13">{caption} </tspan>' if caption else "") + str(whole(value)), "#fff", size, 800, anchor, edge)


def draw(name, t):
    title = "Frame rate in a song on a Raspberry Pi 4"
    said = ". ".join(f"{g}: " + "; ".join(f"{k.lower()} " + (f"{whole(r[0])}, 1% low {whole(r[1])}" if isinstance(r, tuple) else r)
                                          for k, r in rows) for g, rows in GAMES.items())
    sixty, y, bars = X0 + 60 * PX, TOP, []
    for game, rows in GAMES.items():
        bars.append(text(LEFT, y + 20, game, t["ink"], 16, 800 if game == "StepStream" else 600))
        for kind, result in rows:
            bars.append(text(X0 - 92, y + 20, kind, t["soft"], 15))
            if isinstance(result, tuple):
                average, low = (v * PX for v in result)
                strong, rest = COLORS[game]
                bars += [f'<rect x="{X0}" y="{y}" width="{w:.1f}" height="{BAR}" rx="4" fill="{c}"/>' for w, c in ((average, rest), (low, strong))]
                bars += [number(X0 + 8, y + 21, "1%" if average > 130 else "", result[1], 17),
                         number(X0 + average - 9, y + 22, "AVG" if average > 160 else "", result[0], 20, "end")]
            else:
                # The line at 60 stops at the words.
                bars.append(text(X0, y + 20, result, t["soft"], 15, more=f' stroke="{t["bg"]}" stroke-width="8" stroke-linejoin="round" paint-order="stroke"'))
            y += ROW
        y += GROUP
    y -= GROUP
    h = y + 66
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {h}" width="{W}" height="{h}" role="img" '
         f'aria-label="{title} at 1920x1080, no frame limit, the other games with their fastest settings. {said}." '
         'font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif">',
         f'<rect x=".5" y=".5" width="{W - 1}" height="{h - 1}" rx="12" fill="{t["bg"]}" stroke="{t["edge"]}"/>',
         text(LEFT, 48, "Raspberry Pi 4", t["ink"], 24, 700),
         text(LEFT, 74, "4 GB of RAM, overclocked to 2.1 GHz (graphics 750 MHz), Batocera 43.1. Frames per second in a song.", t["soft"], 15),
         f'<path d="M{sixty:.1f} {TOP - 6}V{y}" stroke="{t["ink"]}" stroke-width="1.5" stroke-dasharray="4 4"/>', *bars,
         text(sixty, y + 18, "60: the most that many TVs show", t["soft"], 14, 400, "middle"),
         text(LEFT, y + 46, "* Tested at 1080p with no fps limit. Leave VSync on when you play. 4K is too much for a Pi 4, so Batocera switches to 1080p.", t["soft"], 13), "</svg>"]
    out = Path(__file__).resolve().parents[2] / "docs" / "charts" / f"pi4-compare-{name}.svg"
    out.write_text("".join(s) + "\n", encoding="utf-8", newline="\n")


for name, theme in THEMES.items():
    draw(name, theme)
