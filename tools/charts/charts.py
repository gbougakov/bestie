"""Draws the benchmark charts in the README. usage: python3 tools/charts/charts.py assets"""
import sys

out = sys.argv[1]
ROWS = ["Exact address", "Street prefix + postcode", "Street prefix only", "One-typo search"]
RPS = dict(tick=lambda v: "0" if v == 0 else f"{v // 1000}K", val=lambda v: f"{v:,}")
MS = dict(tick=lambda v: f"{v:,} ms", val=lambda v: f"{v:,g} ms")
BIG = "8 connections, 8 vCPU / 16 GB"
# One figure = one SVG file; each panel is a grouped bar chart with its own axis.
FIGURES = {
    "throughput": dict(title="Requests per second", sub=BIG + " · higher is better", panels=[
        dict(RPS, bestie=[56592, 86527, 50546, 18184], official=[1200, 1485, 193, 586], ticks=[0, 20000, 40000, 60000, 80000], top=90000)]),
    "latency": dict(title="99th-percentile response time", sub=BIG + " · lower is better", panels=[
        dict(MS, bestie=[0.44, 0.25, 0.53, 1.25], official=[39, 17, 372, 81], ticks=[0, 100, 200, 300, 400], top=420)]),
    "constrained": dict(title="Resource constrained", sub="2 connections, 2 vCPU / 4 GB · the official database does not fit in memory", panels=[
        dict(RPS, head="Requests per second · higher is better", bestie=[14555, 26075, 13302, 4445], official=[80, 200, 25, 22], ticks=[0, 10000, 20000], top=28000),
        dict(MS, head="99th-percentile response time · lower is better", bestie=[0.35, 0.22, 0.50, 1.2], official=[303, 41, 736, 1056],
             ticks=[0, 250, 500, 750, 1000], top=1130)]),
}
THEME = {
    "light": dict(text="#191919", sub="#666666", grid="#e8e8e8", s1="#257de0", s2="#f47230"),
    "dark": dict(text="#efefef", sub="#9c9c9c", grid="#303030", s1="#338ced", s2="#e76624"),
}
W, L, PW = 760, 190, 450
BAR, GAP, GROUP = 14, 2, 22
GH = 2 * BAR + GAP
PANEL_H = len(ROWS) * (GH + GROUP) + 26
FONT = "-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif"


def bar(x, y, w, h, c):
    r = min(4, w / 2)
    return f'<path d="M{x},{y}h{w - r:.2f}a{r},{r} 0 0 1 {r},{r}v{h - 2 * r}a{r},{r} 0 0 1 -{r},{r}h-{w - r:.2f}z" fill="{c}"/>'


def panel(p, top, t):
    s = []
    if "head" in p:
        s.append(f'<text x="16" y="{top - 14}" font-size="12" font-weight="600" fill="{t["text"]}">{p["head"]}</text>')
    bottom = top + PANEL_H - 26
    for v in p["ticks"]:
        x = L + v / p["top"] * PW
        s.append(f'<line x1="{x:.1f}" y1="{top - 6}" x2="{x:.1f}" y2="{bottom}" stroke="{t["grid"]}" stroke-width="1"/>')
        s.append(f'<text x="{x:.1f}" y="{bottom + 16}" font-size="11" text-anchor="middle" fill="{t["sub"]}">{p["tick"](v)}</text>')
    for i, row in enumerate(ROWS):
        y = top + i * (GH + GROUP)
        s.append(f'<text x="{L - 10}" y="{y + GH / 2 + 4}" font-size="12" text-anchor="end" fill="{t["text"]}">{row}</text>')
        for k, (key, col) in enumerate((("bestie", t["s1"]), ("official", t["s2"]))):
            v = p[key][i]
            w = max(v / p["top"] * PW, 2)  # keep the smallest bars visible; every bar is labelled with its value
            yy = y + k * (BAR + GAP)
            s.append(bar(L, yy, w, BAR, col))
            s.append(f'<text x="{L + w + 6:.1f}" y="{yy + BAR - 3}" font-size="11" fill="{t["text"]}">{p["val"](v)}</text>')
    return s


for name, f in FIGURES.items():
    for mode, t in THEME.items():
        heads = "head" in f["panels"][0]
        first = 108 if heads else 84
        step = PANEL_H + 44
        H = first + len(f["panels"]) * step - 44
        s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" font-family="{FONT}" role="img" '
             f'aria-label="{f["title"]}: bestie versus the official BeSt web API">',
             f'<text x="16" y="26" font-size="15" font-weight="600" fill="{t["text"]}">{f["title"]}</text>',
             f'<text x="16" y="45" font-size="12" fill="{t["sub"]}">{f["sub"]}</text>']
        lx = 16
        for lab, col in (("bestie", t["s1"]), ("Official BeSt web API", t["s2"])):
            s.append(f'<rect x="{lx}" y="57" width="10" height="10" rx="2" fill="{col}"/><text x="{lx + 15}" y="66" font-size="12" fill="{t["text"]}">{lab}</text>')
            lx += 15 + len(lab) * 6.6 + 18
        for i, p in enumerate(f["panels"]):
            s += panel(p, first + i * step, t)
        s.append("</svg>")
        open(f"{out}/bench-{name}-{mode}.svg", "w").write("\n".join(s) + "\n")
