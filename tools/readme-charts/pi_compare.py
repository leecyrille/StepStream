"""Draws the README's Raspberry Pi 4 comparison: docs/charts/pi4-compare-{light,dark}.svg for
1920x1080 and pi4-compare-720p-{light,dark}.svg for 1280x720, both with 1 GB of RAM (Lee, January 2, 2027: "Just put 1gb on
site then"). OutFox doesn't run with 1 GB, so its rows are with 2 GB ("You can show outfox with 2gb").

Run from the repository root: python tools/readme-charts/pi_compare.py
The same numbers and style as stepstreamgame.com/benchmarks (src/benchmarks.js of the website): change both.
Each game has a row for every kind of background. The whole bar is the average and the strong part is the 1% low.
At the right is the RAM: how much less memory was free in the song than before the game started.
The visualizer is projectM with presets installed (January 2, 2027). With 1 GB it fits because StepStream closes Batocera's menu. The
few dark lines the game draws without presets aren't worth a result (Lee, Jan 2027).
"""
from pathlib import Path

NO_MEMORY = "N/A, ran out of memory"
NO_SONG = "N/A, ran out of memory before a song"
NO_VISUALIZER = "N/A, has no visualizer"
TOO_MUCH = "N/A, not tried, didn't fit at 1080p"
# game: [(what is behind the arrows, (average fps, 1% low, MB of RAM) or why there is no result), ...], no frame limit, each game at its best
ONE_GB = {
    "1080p": {
        "StepStream": [("Picture", (159.8, 69.1, 190)), ("Video", (121.5, 43.0, 297)), ("Visualizer", (102.7, 32.3, 276))],
        "OutFox": [("Picture", NO_SONG), ("Video", NO_SONG), ("Visualizer", "N/A, none during songs")],
        "ITGmania": [("Picture", (63.6, 42.5, 202)), ("Video", (28.4, 21.3, 266)), ("Visualizer", NO_VISUALIZER)],
        "StepMania": [("Picture", (60.3, 41.2, 216)), ("Video", NO_MEMORY), ("Visualizer", NO_VISUALIZER)],
    },
    "720p": {
        "StepStream": [("Picture", (296.3, 128.2, 153)), ("Video", (214.9, 56.1, 253)), ("Visualizer", (145.5, 41.0, 242))],
        "OutFox": [("Picture", (94.9, 49.9, 491)), ("Video", (70.3, 35.0, 503)), ("Visualizer", "N/A, none during songs")],
        "ITGmania": [("Picture", (109.8, 67.2, 130)), ("Video", (47.2, 26.7, 235)), ("Visualizer", NO_VISUALIZER)],
        "StepMania": [("Picture", (93.1, 51.0, 128)), ("Video", NO_MEMORY), ("Visualizer", NO_VISUALIZER)],
    },
}
# No picture shows these now. OutFox's are in both.
TWO_GB = {
    "1080p": {
        "StepStream": [("Picture", (159.5, 65.7, 235)), ("Video", (120.2, 42.2, 366)), ("Visualizer", (99.4, 34.5, 266))],
        "OutFox": [("Picture", NO_SONG), ("Video", NO_SONG), ("Visualizer", "N/A, none during songs")],
        "ITGmania": [("Picture", (62.9, 40.6, 187)), ("Video", (28.1, 19.7, 272)), ("Visualizer", NO_VISUALIZER)],
        "StepMania": [("Picture", (59.5, 36.8, 221)), ("Video", NO_MEMORY), ("Visualizer", NO_VISUALIZER)],
    },
    "720p": {
        "StepStream": [("Picture", (292.5, 97.6, 193)), ("Video", (213.5, 57.5, 316)), ("Visualizer", (150.2, 38.2, 215))],
        "OutFox": [("Picture", (94.9, 49.9, 491)), ("Video", (70.3, 35.0, 503)), ("Visualizer", "N/A, none during songs")],
        "ITGmania": [("Picture", (109.0, 64.6, 126)), ("Video", (45.9, 24.2, 223)), ("Visualizer", NO_VISUALIZER)],
        "StepMania": [("Picture", (92.8, 52.5, 145)), ("Video", NO_MEMORY), ("Visualizer", NO_VISUALIZER)],
    },
    "4K": {
        "StepStream": [("Picture", (43.1, 18.5, 563)), ("Video", (32.7, 14.6, 675)), ("Visualizer", (40.2, 15.8, 502))],
        "OutFox": [("Picture", TOO_MUCH), ("Video", TOO_MUCH), ("Visualizer", "N/A, none during songs")],
        "ITGmania": [("Picture", (18.9, 16.1, 360)), ("Video", (13.5, 11.3, 415)), ("Visualizer", NO_VISUALIZER)],
        "StepMania": [("Picture", (20.3, 17.2, 363)), ("Video", TOO_MUCH), ("Visualizer", NO_VISUALIZER)],
    },
}
# file name: (heading, the line under it, the results)
SETS = {
    "pi4-compare": ("Raspberry Pi 4 (1 GB)", "Limited to 1 GB of RAM", ONE_GB),
}
NAMES = {"OutFox": "OutFox (2 GB)"}  # a game that is shown with more memory than the heading says
# per game: (1% low, the rest up to the average). The rest is dark on both pages, for light numbers.
COLORS = dict(StepStream=("#ec008c", "#63003b"), OutFox=("#3f97f5", "#1a3f67"), ITGmania=("#ef6322", "#642a0e"), StepMania=("#e6b800", "#614d00"))
THEMES = {
    "light": dict(bg="#ffffff", edge="#e7e7e7", ink="#191919", soft="#666666"),
    "dark": dict(bg="#191919", edge="#303030", ink="#efefef", soft="#a8a8a8"),
}
W, BAR, ROW, GROUP, LEFT, X0, TOP = 960, 20, 25, 10, 32, 250, 104
RAM = 88  # the column at the right


def whole(v):
    return int(v + .5)


def text(x, y, s, fill, size=15, weight=400, anchor="start", more=""):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}"{more}>{s}</text>'


def number(x, y, before, value, after, fill, anchor="start"):
    small = lambda words: f'<tspan font-size="12" font-weight="500">{words}</tspan>'
    return text(x, y, small(before) + str(whole(value)) + small(after), fill, 16, 600, anchor)


def draw(file, heading, ram, size, games, name, t):
    title = f"{heading} - {size}"
    px = (W - LEFT - RAM - X0) / max(r[0] for rows in games.values() for _, r in rows if isinstance(r, tuple))  # pixels per fps
    said = ". ".join(f"{NAMES.get(g, g)}: " + "; ".join(f"{k.lower()} " + (f"{whole(r[0])}, 1% low {whole(r[1])}, {r[2]} MB of RAM" if isinstance(r, tuple) else r)
                                          for k, r in rows) for g, rows in games.items())
    y, bars = TOP, [text(W - LEFT, TOP - 8, "RAM", t["soft"], 14, 400, "end")]
    for game, rows in games.items():
        bars.append(text(LEFT, y + 15, NAMES.get(game, game), t["ink"], 16, 800 if game == "StepStream" else 600))
        for kind, result in rows:
            bars.append(text(X0 - 92, y + 15, kind, t["soft"], 15))
            if isinstance(result, tuple):
                average, low = (v * px for v in result[:2])
                strong, rest = COLORS[game]
                bars += [f'<rect x="{X0}" y="{y}" width="{w:.1f}" height="{BAR}" rx="4" fill="{c}"/>' for w, c in ((average, rest), (low, strong))]
                bars.append(number(X0 + 10, y + 15.5, "1% " if low > 55 else "", result[1], "", "#fff" if game == "StepStream" else "#111"))
                # The average is in the darker part where it has room, otherwise behind the bar.
                inside = average - low > 110
                bars.append(number(X0 + average + (-10 if inside else 8), y + 15.5, "AVG ", result[0], " FPS", "#fff" if inside else t["ink"], "end" if inside else "start"))
                bars.append(text(W - LEFT, y + 15, f"{result[2]:,} MB", t["ink"], 15, 400, "end"))
            else:
                bars.append(text(X0, y + 15, result, t["soft"], 15))
            y += ROW
        y += GROUP
    y -= GROUP
    h = y + 18
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {h}" width="{W}" height="{h}" role="img" '
         f'aria-label="{title}: frames per second in a song without a limit, the other games with their fastest settings. {said}." '
         'font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif">',
         f'<rect x=".5" y=".5" width="{W - 1}" height="{h - 1}" rx="12" fill="{t["bg"]}" stroke="{t["edge"]}"/>',
         text(LEFT, 48, title, t["ink"], 24, 700),
         text(LEFT, 74, f"{ram}, overclocked to 2.1 GHz (graphics 750 MHz), Batocera 43.1.", t["soft"], 15),
         *bars,
         "</svg>"]
    out = Path(__file__).resolve().parents[2] / "docs" / "charts" / f"{file}-{'' if size == '1080p' else size + '-'}{name}.svg"
    out.write_text("".join(s) + "\n", encoding="utf-8", newline="\n")


for file, (heading, ram, sizes) in SETS.items():
    for size, games in sizes.items():
        for name, theme in THEMES.items():
            draw(file, heading, ram, size, games, name, theme)
