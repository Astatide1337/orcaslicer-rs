"""Random drawings with all that the reader knows, and with mistakes."""
import random, sys
rng = random.Random(int(sys.argv[1]))
pick = rng.choice
def num(lo=-20, hi=120):
    v = rng.uniform(lo, hi)
    return pick([f"{v:.0f}", f"{v:.1f}", f"{v:.3f}", f"{v:.2e}", f"+{abs(v):.2f}", f"{v:.1f}".replace("0.", ".")])
def length(lo=1, hi=80):
    return num(lo, hi).lstrip("+") + pick([""] * 8 + ["px", "mm", "cm", "pt", "pc", "in", "em", "ex", "%", "zz"])
def sep(): return pick([" ", ",", ", ", "  ", " ,"])
def nums(n, lo=-20, hi=120): return sep().join(num(lo, hi) for _ in range(n))
def path():
    d = []
    for _ in range(rng.randrange(1, 4)):
        d.append(pick("Mm") + pick(["", " "]) + nums(2) + (" " + nums(2 * rng.randrange(1, 4)) if rng.random() < .2 else ""))
        for _ in range(rng.randrange(1, 7)):
            c = pick("LlHhVvCcSsQqTtAa")
            n = {"l": 2, "h": 1, "v": 1, "c": 6, "s": 4, "q": 4, "t": 2}.get(c.lower())
            lo, hi = (-40, 40) if c.islower() else (-20, 120)
            if c in "Aa":
                args = " ".join([num(-5, 60), num(-5, 60), num(-90, 90), pick("01"), pick("01"), nums(2, lo, hi)])
                if rng.random() < .2: args = f"{num(1,50)} {num(1,50)} 0 {pick('01')}{pick('01')}{nums(2, lo, hi)}"
            else:
                args = nums(n * (2 if rng.random() < .15 else 1), lo, hi)
            d.append(c + args)
        if rng.random() < .7: d.append(pick("Zz"))
    s = "".join(d)
    if rng.random() < .04: s = s[:rng.randrange(len(s) + 1)]
    if rng.random() < .04:
        k = rng.randrange(len(s) + 1); s = s[:k] + pick("xe.-,BMZ#") + s[k:]
    return s
def transform():
    out = []
    for _ in range(rng.randrange(1, 4)):
        out.append(pick([
            lambda: f"translate({num(-30,30)}{sep()}{num(-30,30)})", lambda: f"translate({num(-30,30)})",
            lambda: f"scale({num(-2,3)})", lambda: f"scale({num(-2,3)},{num(.1,3)})",
            lambda: f"rotate({num(-180,180)})", lambda: f"rotate({num(-180,180)} {num()} {num()})",
            lambda: f"skewX({num(-45,45)})", lambda: f"skewY({num(-45,45)})",
            lambda: f"matrix({sep().join(num(-2,2) for _ in range(6))})", lambda: "junk(1)"])())
    return sep().join(out)
def paint(): return pick(["none", "none", "red", "#123", "#a0b1c2", "rgb(1,2,3)", "rgb(10%,20%,30%)", "url(#g1)", "url(#g2)", "url(#no)", "currentColor", ""])
def styles():
    s = {}
    if rng.random() < .6: s["fill"] = paint()
    if rng.random() < .6: s["stroke"] = paint()
    if rng.random() < .6: s["stroke-width"] = length(0, 9)
    if rng.random() < .3: s["stroke-linejoin"] = pick(["miter", "round", "bevel", "odd"])
    if rng.random() < .3: s["stroke-linecap"] = pick(["butt", "round", "square", "odd"])
    if rng.random() < .3: s["stroke-miterlimit"] = num(0, 10)
    if rng.random() < .25: s["stroke-dasharray"] = pick(["none", sep().join(length(0, 20) for _ in range(rng.randrange(1, 11)))])
    if rng.random() < .2: s["stroke-dashoffset"] = num(-30, 30)
    if rng.random() < .3: s["fill-rule"] = pick(["evenodd", "nonzero", "odd"])
    if rng.random() < .1: s["opacity"] = pick(["0", ".5", "1", "2", "-1"])
    if rng.random() < .05: s["display"] = pick(["none", "inline"])
    if rng.random() < .1: s["font-size"] = length(5, 30)
    return s
def attrs():
    s, css, out = styles(), [], []
    for k, v in s.items():
        if rng.random() < .5: css.append(k + pick([":", ": ", " :", " : "]) + v)
        else: out.append(f'{k}{pick(["=", "=", " = "])}"{v}"' if rng.random() < .9 else f"{k}='{v}'")
    if rng.random() < .05: css.append(pick(["fill", "stroke", "junk", "", " "]))
    if css: out.append('style="' + pick(["", " "]) + pick([";", "; ", " ;"]).join(css) + pick(["", ";", " "]) + '"')
    if rng.random() < .35: out.append(f'transform="{transform()}"')
    if rng.random() < .3: out.append(f'id="{pick("abcd")}{rng.randrange(99)}"')
    if rng.random() < .1: out.append(f'class="c{rng.randrange(3)}"')
    rng.shuffle(out)
    return (" " + " ".join(out)) if out else ""
def put(name, **kw):
    items = [f'{k}="{v}"' for k, v in kw.items() if rng.random() < .95]
    a = " " + " ".join(items)
    a = a + attrs() if rng.random() < .7 else attrs() + a
    return f"<{name}{a}/>" if rng.random() < .9 else f"<{name}{a}></{name}>"
def shape(depth=0):
    k = rng.randrange(10 if depth < 3 else 8)
    if k < 3: return put("path", d=path())
    if k == 3:
        r = {}
        if rng.random() < .4: r["rx"] = length(0, 30)
        if rng.random() < .4: r["ry"] = length(0, 30)
        return put("rect", x=length(-10, 60), y=length(-10, 60), width=length(-2, 80), height=length(-2, 80), **r)
    if k == 4: return put("circle", cx=length(), cy=length(), r=length(-1, 40))
    if k == 5: return put("ellipse", cx=length(), cy=length(), rx=length(-1, 40), ry=length(-1, 40))
    if k == 6: return put("line", x1=length(), y1=length(), x2=length(), y2=length())
    if k == 7: return put(pick(["polygon", "polyline"]), points=nums(2 * rng.randrange(1, 7) + (rng.random() < .1)))
    inner = "".join(shape(depth + 1) for _ in range(rng.randrange(0, 4)))
    return f"<g{attrs()}>{inner}</g>"
def gradient(name):
    k = pick(["linearGradient", "radialGradient"])
    a = f' gradientTransform="{transform()}"' if rng.random() < .3 else ""
    if rng.random() < .3: a += f' xlink:href="#{pick(["g1", "g2", "no"])}"'
    if rng.random() < .3: a += f' gradientUnits="{pick(["userSpaceOnUse", "objectBoundingBox"])}"'
    stops = "".join(f'<stop offset="{num(0,1)}" stop-color="{pick(["red", "#fff"])}"/>' for _ in range(rng.randrange(0, 3)))
    return f'<{k} id="{name}"{a}>{stops}</{k}>'
def document():
    a = ""
    if rng.random() < .8: a += f' width="{length(20, 200)}"'
    if rng.random() < .8: a += f' height="{length(20, 200)}"'
    if rng.random() < .6: a += f' viewBox="{nums(2, -20, 20)} {nums(2, 20, 200)}"'
    if rng.random() < .4: a += f' preserveAspectRatio="{pick(["none", "xMinYMin", "xMidYMid", "xMaxYMax", "xMinYMax", "xMaxYMid"])}{pick(["", " meet", " slice"])}"'
    body = []
    if rng.random() < .15: body.append(pick(["<!-- x > y -->", "<title>t</title>", "<use href='#a1'/>", "<style>.c1{fill:none;stroke:red} .c2 { stroke-width : 3 }</style>", "<text x='1'>hi</text>"]))
    for g in ["g1", "g2"]:
        if rng.random() < .5: body.append(pick(["<defs>%s</defs>", "%s"]) % gradient(g))
    if rng.random() < .1: body.append(f"<defs>{shape()}</defs>")
    body += [shape() for _ in range(rng.randrange(1, 5))]
    s = pick(["", '<?xml version="1.0"?>']) + f'<svg xmlns="http://www.w3.org/2000/svg"{a}>' + "".join(body) + "</svg>"
    if rng.random() < .03: s = s[:rng.randrange(5, len(s))]
    if rng.random() < .03:
        k = rng.randrange(5, len(s)); s = s[:k] + pick(["<", ">", '"', "'", "/", "=", " ", "\t"]) + s[k:]
    return s
for i in range(int(sys.argv[2])):
    if i % 2: scale, tolerance = 1000000, pick([1e10, 1e8, 1e9, 4e10])
    else: scale, tolerance = pick([1000, 50000, 1000000]), pick([.3, 10, 1e4])
    if tolerance < 1 and scale > 1000: tolerance = 1e4 if rng.random() < .8 else .3
    print("svg", scale, f"{tolerance:.0f}" if tolerance >= 1 else tolerance, document())
