"""Small numerical reports and oblique terrain prints from the engine's survey."""
from array import array
import base64
import io
import math
import sys

# paper, deep water, shallows, strand, low rock, high rock, light and cut face
PAINT = {
    "lichen": ("f1eddc", "426466", "91ada0", "dbbf84", "6e7c56", "a6a583", "fff0bd", "685d4b"),
    "crepuscule": ("f2e4d7", "4f586f", "b19a96", "dfb284", "945f58", "b98a78", "ffe5ac", "714f56"),
    "porcelaine": ("e6eceb", "435677", "8baeb9", "e1d8b7", "7386a0", "c0ccd0", "fff2d6", "5a667c"),
}


def floats(encoded):
    values = array("f")
    values.frombytes(base64.b64decode(encoded))
    if sys.byteorder != "little":
        values.byteswap()
    return values


def inspect(survey, probes=()):
    heights = floats(survey["elevation"])
    width, height, pitch = (survey[k] for k in ("width", "height", "pitch"))
    ox, oz = survey["origin"]

    def location(i):
        return [ox + (i % width + 0.5) * pitch, oz + (i // width + 0.5) * pitch]

    if not isinstance(probes, (tuple, list)) or len(probes) > 32:
        raise ValueError("Supply at most 32 probe positions")
    readings = []
    delta = floats(survey["sculpt"]) if probes else None
    cover = base64.b64decode(survey["cover"]) if probes else None
    for p in probes:
        if not isinstance(p, list) or len(p) != 2 or not all(type(v) in (int, float) for v in p):
            raise ValueError("A probe is [x, z] in metres")
        if not (ox <= p[0] < ox + width * pitch and oz <= p[1] < oz + height * pitch):
            raise ValueError("Probe is outside this survey")
        col, row = math.floor((p[0] - ox) / pitch), math.floor((p[1] - oz) / pitch)
        i = row * width + col
        readings.append(dict(xz=location(i), elevation_m=heights[i], change_m=delta[i], soil_id=cover[i*4+1]))
    peak = max(heights)
    return dict(model=survey["model"], size=[width,height], pitch_m=pitch,
                range_m=[min(heights), peak], peak_xz=location(heights.index(peak)),
                land_area_m2=sum(v > 0 for v in heights)*pitch*pitch,
                cycles=sum(b["cycles"] for b in survey["budgets"]), budgets=survey["budgets"], probes=readings)


def compare(first, last, include_field=False):
    """Signed surface change in a common frame. Sea level is zero metres."""
    import numpy as np
    if any(first[key] != last[key] for key in ("width", "height", "origin", "pitch")):
        raise ValueError("Survey grids differ between cycles")
    before, after = [np.frombuffer(base64.b64decode(s["elevation"]), dtype="<f4") for s in (first, last)]
    delta = after - before
    pitch = first["pitch"]
    area = pitch*pitch
    def extreme(index):
        x, z = first["origin"]
        return {"xz": [x + (int(index) % first["width"] + 0.5)*pitch,
                       z + (int(index) // first["width"] + 0.5)*pitch], "delta_m": float(delta[index])}
    result = dict(start=sum(b["cycles"] for b in first["budgets"]), end=sum(b["cycles"] for b in last["budgets"]),
                  raised_m3=float(delta.clip(min=0).sum(dtype=np.float64))*area,
                  lowered_m3=float((-delta).clip(min=0).sum(dtype=np.float64))*area,
                  emerged_m2=int(np.count_nonzero((before <= 0) & (after > 0)))*area,
                  submerged_m2=int(np.count_nonzero((before > 0) & (after <= 0)))*area,
                  affected_m2=int(np.count_nonzero(np.abs(delta) >= 0.1))*area,
                  greatest_rise=extreme(delta.argmax()) if delta.max() > 0 else None,
                  greatest_fall=extreme(delta.argmin()) if delta.min() < 0 else None)
    if include_field:
        result.update(width=first["width"], height=first["height"], pitch=pitch, origin=first["origin"],
                      delta=base64.b64encode(delta.astype("<f4", copy=False).tobytes()).decode("ascii"))
    return result


def plate(survey, palette="lichen", azimuth=35, exaggeration=2.4):
    try:
        import numpy as np
        from PIL import Image
    except ImportError as exc:
        raise RuntimeError("Install the project's NumPy and Pillow requirements to render plates") from exc
    angle = math.radians(azimuth)
    paper, sea, shallows, sand, rock, high, sun, cut = [np.array(tuple(bytes.fromhex(c))) for c in PAINT[palette]]
    def mix(a, b, weight):
        return a + (b-a)*np.clip(weight,0,1)[...,None]

    w,h,pitch = survey["width"],survey["height"],survey["pitch"]
    elev = floats(survey["elevation"])
    cover = base64.b64decode(survey["cover"])
    x0,z0,x1,z1 = 0,0,w-1,h-1
    # Frame the event footprint once. The empty substrate and its later cycles
    # keep the same horizontal composition.
    local = [p for p in survey["recipe"].get("passes", []) if p["radius"] > 0]
    if survey.get("model") == "workbench" and local:
        bounds = []
        for axis, origin, limit in zip(("x","z"), survey["origin"], (w,h)):
            lo = max(0, math.floor((min(p[axis]-p["radius"] for p in local)-origin)/pitch)-2)
            hi = min(limit-1, math.ceil((max(p[axis]+p["radius"] for p in local)-origin)/pitch)+2)
            bounds.append((lo, hi))
        if all(hi-lo >= 4 for lo,hi in bounds):
            (x0,x1),(z0,z1) = bounds
    height = np.asarray(elev).reshape(h,w)[z0:z1+1,x0:x1+1]
    terrain = np.maximum(height,0)
    nz,nx = height.shape
    dz,dx = np.gradient(terrain,pitch)
    # Light comes from the same world direction as the cast terrain shadows.
    length = np.sqrt(1 + (dx*dx+dz*dz)*2.25)
    light = (0.66 + 0.96*dx + 0.72*dz)/length
    ground = mix(rock,high,terrain/95)
    soils = np.frombuffer(cover,np.uint8).reshape(h,w,4)[z0:z1+1,x0:x1+1,1]
    # Pigments follow the surveyed surface material through every stage of replay.
    ground = mix(ground, sand, 0.45*(soils==8) + 0.28*(soils==2))
    ground = mix(ground, cut, 0.31*(soils==7) + 0.20*(soils==10))
    ground = mix(ground, paper, 0.42*(soils==5) + 0.68*(soils==9))
    ground = mix(sand,ground,terrain/4.5)
    ground = mix(ground,sun,(light-0.44)*0.58)
    ground = mix(ground,cut,(0.44-light)*0.70)
    shade = np.zeros_like(height)
    for k in (1,2,3,5,8,12,17):
        if k >= min(nx,nz): break
        rise = terrain[:-k,:-k] - terrain[k:,k:] - k*pitch*0.52
        shade[k:,k:] = np.maximum(shade[k:,k:],np.clip(rise/(k*pitch+2),0,1))
    ground = mix(ground,cut,shade*0.32)
    water = mix(shallows,sea,np.power(np.maximum(-height,0)/32,0.7))
    colors = np.where((height>0)[...,None],ground,water)
    if survey.get("water"):
        depth = np.asarray(floats(survey["water"])).reshape(h,w)[z0:z1+1,x0:x1+1]
        colors = mix(colors,mix(shallows,sea,depth/16),np.minimum(1,depth/1.5))
        terrain = np.maximum(terrain,height+depth)
    # Orthographic height-field scan. The nearest visible strip in each pixel
    # column occludes the surfaces behind it. Bilinear samples preserve ridges
    # without projecting a block of flat paint for every survey cell.
    ca,sa = math.cos(angle),math.sin(angle)
    rx,rz = (nx-1)*pitch/2,(nz-1)*pitch/2
    half_u,half_v = abs(ca)*rx+abs(sa)*rz,abs(sa)*rx+abs(ca)*rz
    projection = 0.85*exaggeration
    zz,xx = np.ogrid[-rz:rz:complex(nz),-rx:rx:complex(nx)]
    ys = (xx*sa+zz*ca)*0.52 - terrain*projection
    ymin,ymax = float(ys.min()),float(ys.max())
    width,height_px = 1120,620
    scale = min((width-60)/(2*half_u),(height_px-76)/max(1,ymax-ymin))
    mid_y = (height_px-16)/2-(ymin+ymax)*scale/2
    screen = np.empty((height_px,width,3),np.uint8)
    screen[:] = paper
    axis = (np.arange(width)+0.5-width/2)/scale
    horizon = np.full(width,height_px,dtype=int)
    step = min(pitch*0.5,1.0/(0.52*scale))
    for depth in np.linspace(half_v,-half_v,math.ceil(2*half_v/step)+1):
        col = (axis*ca + depth*sa + rx)/pitch
        row = (-axis*sa + depth*ca + rz)/pitch
        ix = np.flatnonzero((col>=0)&(col<nx-1)&(row>=0)&(row<nz-1))
        if not ix.size: continue
        cx,cz = col[ix],row[ix]
        x,z = cx.astype(int),cz.astype(int)
        a,b = cx-x,cz-z
        def interpolate(field,a,b):
            return ((1-a)*(1-b)*field[z,x]+a*(1-b)*field[z,x+1]
                    +(1-a)*b*field[z+1,x]+a*b*field[z+1,x+1])
        metres = interpolate(terrain,a,b)
        y = np.clip(np.rint(mid_y+(depth*0.52-metres*projection)*scale),0,height_px-18).astype(int)
        first = horizon[ix]==height_px
        if first.any():
            for dy in range(1,17):
                screen[y[first]+dy,ix[first]] = cut*(0.78+0.15*(dy<4)+0.06*(dy%7<3)) + paper*0.10
            horizon[ix[first]] = y[first]+1
        color = interpolate(colors,a[:,None],b[:,None])
        pigment = np.sin(cx*2.7+cz*0.77+np.sin(cz*1.6))*1.6
        contours = (metres>3)*np.maximum(0,1-np.abs((metres+2.5)%5-2.5)/0.28)
        color = np.clip(color+pigment[:,None]-contours[:,None]*5,0,255).astype(np.uint8)
        span = horizon[ix]-y
        for dy in range(max(0,int(span.max()))):
            visible = span>dy
            screen[y[visible]+dy,ix[visible]] = color[visible]
        horizon[ix] = np.minimum(horizon[ix],y)
    result = io.BytesIO()
    Image.fromarray(screen).save(result,format="PNG")
    return result.getvalue()


def chart(survey):
    """North-up SVG with a raster relief and vector labels in survey coordinates."""
    from xml.etree import ElementTree as ET
    import numpy as np
    from PIL import Image

    w, h, pitch = (survey[k] for k in ("width", "height", "pitch"))
    heights = np.asarray(floats(survey["elevation"])).reshape(h, w)
    dz, dx = np.gradient(heights, pitch)
    shade = np.clip((0.7 + dx + 0.75 * dz) / np.sqrt(1 + dx * dx + dz * dz), 0.1, 1.15)
    dry = heights >= 0
    low = np.where(dry[..., None], [132, 150, 103], [147, 181, 176])
    high = np.where(dry[..., None], [205, 196, 163], [59, 99, 114])
    blend = np.clip(np.where(dry, heights / 140, -heights / 55), 0, 1)
    pixels = (low + (high - low) * blend[..., None]) * (0.72 + 0.39 * shade[..., None])
    image = io.BytesIO()
    Image.fromarray(np.uint8(np.clip(pixels, 0, 255))).save(image, format="PNG")
    scale = 960 / w
    bottom = 52 + h * scale
    svg = ET.Element("svg", xmlns="http://www.w3.org/2000/svg", viewBox=f"0 0 960 {bottom + 36:g}")
    ET.SubElement(svg, "rect", width="100%", height="100%", fill="#f3eedc")
    def label(x, y, value, size):
        ET.SubElement(svg, "text", x=str(x), y=str(y), fill="#263e3d", **{"font-size":str(size)}).text = value
    label(16, 34, str(survey["recipe"].get("title") or survey["model"]), 25)
    ET.SubElement(svg, "image", x="0", y="52", width="960", height=str(h * scale),
                  href="data:image/png;base64," + base64.b64encode(image.getvalue()).decode())
    ox, oz = survey["origin"]
    for pin in survey["regions"]:
        x = (pin["x"] - ox) * scale / pitch
        y = (pin["z"] - oz) * scale / pitch
        if 0 <= x < 960 and 0 <= y < h * scale:
            label(round(x, 2), round(52 + y, 2), pin["name"], 14)
    label(16, round(bottom + 25, 2), f"↑ N   ·   {w * pitch:g} × {h * pitch:g} m", 16)
    return ET.tostring(svg, encoding="unicode")
