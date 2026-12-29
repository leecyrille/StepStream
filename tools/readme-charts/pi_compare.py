"""Draws the README's Raspberry Pi 4 comparison: docs/charts/pi4-compare-{light,dark}.svg

Run from the repository root: python tools/readme-charts/pi_compare.py
The same numbers and style as stepstreamgame.com/benchmarks (src/benchmarks.js of the website): change both.
The whole bar is the average and the strong part is the 1% low. All panels share one scale.
"""
from pathlib import Path

# (title, note under it, [(game, average fps, 1% low), ...]), no frame limit, each game at its best
PANELS = [
    ("With a still picture", "", [("StepStream", 161.7, 73.6), ("ITGmania", 50.2, 36.8), ("OutFox", 49.7, 33.3), ("StepMania", 48.8, 37.1)]),
    ("With a video", "StepMania ran out of memory with the video each time, so it has no result.",
     [("StepStream", 126.2, 52.6), ("OutFox", 39.8, 23.1), ("ITGmania", 27.4, 23.6)]),
    ("With a visualizer", "The other games don't come with a music visualizer during play.", [("StepStream", 149.8, 60.8)]),
]
# per game: (1% low, the rest up to the average)
THEMES = {
    "light": dict(bg="#ffffff", edge="#e7e7e7", ink="#191919", soft="#666666", line="#666666", games=dict(
        StepStream=("#d6006e", "#f4b3d2"), OutFox=("#257de0", "#b3d2f6"), ITGmania=("#e4570a", "#f8c8ae"), StepMania=("#dcae00", "#f5e3a0"))),
    "dark": dict(bg="#191919", edge="#303030", ink="#efefef", soft="#9c9c9c", line="#c8c8c8", games=dict(
        StepStream=("#ff3d9a", "#7a2450"), OutFox=("#3f97f5", "#23476d"), ITGmania=("#ef6322", "#6f3620"), StepMania=("#e6b800", "#67530f"))),
}
W, BAR, ROW, NAME, LEFT, TOP = 960, 24, 36, 104, 32, 140
PX = (W - 2 * LEFT - NAME - 150) / max(a for _, _, rows in PANELS for _, a, _ in rows)  # pixels per fps


def bar(x, y, w, fill):
    r = 4
    return (f'<path d="M{x} {y}h{w - r:.1f}a{r} {r} 0 0 1 {r} {r}v{BAR - 2 * r}a{r} {r} 0 0 1 -{r} {r}'
            f'h-{w - r:.1f}z" fill="{fill}"/>')


def text(x, y, s, fill, size=15, weight=400, anchor="start"):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}">{s}</text>'


def whole(v):
    return int(v + .5)


def panel(y, title, note, rows, t):
    """The panel's drawing and the height it takes."""
    x0, top, sixty = LEFT + NAME, y + 16, LEFT + NAME + 60 * PX
    out = [text(LEFT, y, title, t["ink"], 17, 600)]
    for i, (game, average, low) in enumerate(rows):
        ry, weight = top + i * ROW, 700 if game == "StepStream" else 400
        strong, rest = t["games"][game]
        out += [text(x0 - 12, ry + 17, game, t["ink"], 15, weight, "end"), bar(x0, ry, average * PX, rest), bar(x0, ry, low * PX, strong)]
        end = x0 + average * PX + 9
        # A number that would sit on the line at 60 moves past it.
        end = sixty + 9 if end - 4 < sixty < end + 100 else end
        out.append(text(end, ry + 18, f'<tspan font-size="18" font-weight="700">{whole(average)}</tspan>'
                                      f'<tspan dx="8" fill="{t["soft"]}">1% low {whole(low)}</tspan>', t["ink"], 13))
    bottom = top + len(rows) * ROW - (ROW - BAR)
    out.append(f'<path d="M{sixty:.1f} {top - 5}V{bottom + 5}" stroke="{t["line"]}" stroke-width="1.5" stroke-dasharray="4 4"/>')
    out.append(text(sixty, bottom + 21, "60: the most that many TVs show", t["soft"], 13, 400, "middle"))
    if note:
        out.append(text(LEFT, bottom + 44, note, t["soft"], 14))
    return "".join(out), bottom - y + (84 if note else 62)


def draw(name, t):
    title = "Frame rate in a song on a Raspberry Pi 4"
    said = ". ".join(f"{p}: " + ", ".join(f"{g} {whole(a)}, 1% low {whole(low)}" for g, a, low in rows) for p, _, rows in PANELS)
    s, y = [], TOP
    for p in PANELS:
        drawn, height = panel(y, *p, t)
        s.append(drawn)
        y += height
    h = y - 14
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {h}" width="{W}" height="{h}" role="img" '
         f'aria-label="{title} at 1920x1080, no frame limit, each game at its best. {said}." '
         'font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif">',
         f'<rect x=".5" y=".5" width="{W - 1}" height="{h - 1}" rx="12" fill="{t["bg"]}" stroke="{t["edge"]}"/>',
         text(LEFT, 48, title, t["ink"], 24, 700),
         text(LEFT, 74, "A normal song at 1920x1080, each game at its best. Frames per second with no frame limit.", t["soft"], 15),
         text(LEFT, 96, "The whole bar is the average. The strong part is the 1% low: the average over the slowest 1% of the frames.", t["soft"], 15),
         *s, "</svg>"]
    out = Path(__file__).resolve().parents[2] / "docs" / "charts" / f"pi4-compare-{name}.svg"
    out.write_text("".join(s) + "\n", encoding="utf-8", newline="\n")


for name, theme in THEMES.items():
    draw(name, theme)
