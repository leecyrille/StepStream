"""Draws the README's Raspberry Pi 4 comparison: docs/charts/pi4-compare-{light,dark}.svg

Run from the repository root: python tools/readme-charts/pi_compare.py
Both panels share one scale, so bar lengths compare between them.
"""
from pathlib import Path

GAMES = ["StepStream", "OutFox", "ITGmania", "StepMania"]
# (title, [(still picture, visualizer or video), ...] in the order of GAMES), average fps with no frame limit
PANELS = [
    ("720p", [(219.4, 191.4), (56.4, 38.7), (44.2, 28.6), (37.0, 22.7)]),
    ("1080p", [(106.9, 98.5), (22.9, 18.2), (26.5, 19.4), (21.0, 15.6)]),
]
# per game: (still picture, visualizer or video)
THEMES = {
    "light": dict(bg="#ffffff", edge="#e7e7e7", ink="#191919", soft="#666666", axis="#c2c2c2", games=[
        ("#d6006e", "#f28abc"), ("#257de0", "#92bff1"), ("#e4570a", "#f4a981"), ("#dcae00", "#f0d880")]),
    "dark": dict(bg="#191919", edge="#303030", ink="#efefef", soft="#9c9c9c", axis="#474747", games=[
        ("#ff3d9a", "#99285f"), ("#3f97f5", "#28598f"), ("#ef6322", "#8c4120"), ("#e6b800", "#83690f")]),
}
KEYS = ["Still picture behind the notes", "Visualizer on (StepStream) or a background video (the others have no visualizer)"]
W, H, BAR, GAP, ROW, NAME, LEFT, TOPS = 960, 604, 13, 2, 44, 104, 32, (178, 392)
PX = (W - 2 * LEFT - NAME - 40) / max(v for _, rows in PANELS for r in rows for v in r)  # pixels per fps


def bar(x, y, w, fill):
    r = min(4, w / 2)
    return (f'<path d="M{x} {y}h{w - r:.1f}a{r} {r} 0 0 1 {r} {r}v{BAR - 2 * r}a{r} {r} 0 0 1 -{r} {r}'
            f'h-{w - r:.1f}z" fill="{fill}"/>')


def text(x, y, s, fill, size=15, weight=400, anchor="start"):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}">{s}</text>'


def panel(y, title, rows, t):
    x0, top = LEFT + NAME, y + 16
    bottom = top + len(rows) * ROW - (ROW - 2 * BAR - GAP)
    out = [text(LEFT, y, title, t["ink"], 17, 600)]
    for i, (game, values) in enumerate(zip(GAMES, rows)):
        ry, weight = top + i * ROW, 700 if i == 0 else 400
        out.append(text(x0 - 12, ry + BAR + 6, game, t["ink"], 15, weight, "end"))
        for k, v in enumerate(values):
            by = ry + k * (BAR + GAP)
            out.append(bar(x0, by, v * PX, t["games"][i][k]))
            out.append(text(x0 + v * PX + 7, by + BAR - 2, f"{int(v + .5)}", t["ink"], 13, weight))
    out.append(f'<path d="M{x0} {top - 6}V{bottom + 6}" stroke="{t["axis"]}" stroke-width="1"/>')
    return "".join(out)


def draw(name, t):
    title = "Frame rate in a song on a Raspberry Pi 4"
    said = "; ".join(f"{p}: " + ", ".join(f"{g} {int(a + .5)} and {int(b + .5)}" for g, (a, b) in zip(GAMES, rows)) for p, rows in PANELS)
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" '
         f'aria-label="{title}, no frame limit, with a still picture and with the visualizer or a video. {said}" '
         'font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif">',
         f'<rect x=".5" y=".5" width="{W - 1}" height="{H - 1}" rx="12" fill="{t["bg"]}" stroke="{t["edge"]}"/>',
         text(LEFT, 48, title, t["ink"], 24, 700),
         text(LEFT, 74, "Average frames per second with no frame limit, on a track full of mines as a worst case", t["soft"], 15)]
    for k, what in enumerate(KEYS):
        y = 93 + 22 * k
        for i in range(len(GAMES)):
            s.append(f'<rect x="{LEFT + 16 * i}" y="{y}" width="14" height="13" rx="3" fill="{t["games"][i][k]}"/>')
        s.append(text(LEFT + 72, y + 11.5, what, t["ink"], 14))
    s += [panel(y, p, rows, t) for y, (p, rows) in zip(TOPS, PANELS)] + ["</svg>"]
    out = Path(__file__).resolve().parents[2] / "docs" / "charts" / f"pi4-compare-{name}.svg"
    out.write_text("".join(s) + "\n", encoding="utf-8", newline="\n")


for name, theme in THEMES.items():
    draw(name, theme)
