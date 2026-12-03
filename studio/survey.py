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


def survey_cycle(survey):
    if "cycle" in survey:
        return survey["cycle"]
    return sum(budget["cycles"] for budget in survey["budgets"])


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
    stems = {p["cell"]: p for p in survey.get("plants", ())} if probes else {}
    ground_fields = {key: floats(survey[key]) for key in ("herbs", "flowers", "beach_sand") if probes and key in survey}
    for p in probes:
        if not isinstance(p, list) or len(p) != 2 or not all(type(v) in (int, float) for v in p):
            raise ValueError("A probe is [x, z] in metres")
        if not (ox <= p[0] < ox + width * pitch and oz <= p[1] < oz + height * pitch):
            raise ValueError("Probe is outside this survey")
        col, row = math.floor((p[0] - ox) / pitch), math.floor((p[1] - oz) / pitch)
        i = row * width + col
        reading = dict(xz=location(i), elevation_m=heights[i], change_m=delta[i], soil_id=cover[i*4+1])
        if i in stems:
            reading["plant"] = stems[i]
        for field, values in ground_fields.items():
            reading[{"herbs": "herb_cover_fraction", "flowers": "flower_cover_fraction", "beach_sand": "beach_sand_m"}[field]] = values[i]
        readings.append(reading)
    peak = max(heights)
    sea_level = (survey.get("recipe") or {}).get("sea_level", 0.0)
    dry_cells = len(heights) if sea_level is None else sum(v > sea_level for v in heights)
    timeline = {key: survey[key] for key in ("base_cycle", "total_cycles", "events_applied", "strokes_applied", "influence_reports", "cave_water_m3")
                if key in survey}
    return dict(model=survey["model"], size=[width,height], pitch_m=pitch, sea_level_m=sea_level,
                range_m=[min(heights), peak], peak_xz=location(heights.index(peak)),
                land_area_m2=dry_cells*pitch*pitch,
                cycles=survey_cycle(survey), budgets=survey["budgets"], probes=readings, **timeline)


def compare(first, last, include_field=False):
    """Signed surface change in a common frame relative to explicit or 0 m sea level."""
    import numpy as np
    if any(first[key] != last[key] for key in ("width", "height", "origin", "pitch")):
        raise ValueError("Survey grids differ between cycles")
    before, after = [np.frombuffer(base64.b64decode(s["elevation"]), dtype="<f4") for s in (first, last)]
    delta = after - before
    pitch = first["pitch"]
    area = pitch*pitch
    sea = (last.get("recipe") or first.get("recipe") or {}).get("sea_level", 0.0)
    emerged = 0 if sea is None else int(np.count_nonzero((before <= sea) & (after > sea))) * area
    submerged = 0 if sea is None else int(np.count_nonzero((before > sea) & (after <= sea))) * area
    def extreme(index):
        x, z = first["origin"]
        return {"xz": [x + (int(index) % first["width"] + 0.5)*pitch,
                       z + (int(index) // first["width"] + 0.5)*pitch], "delta_m": float(delta[index])}
    result = dict(start=survey_cycle(first), end=survey_cycle(last),
                  raised_m3=float(delta.clip(min=0).sum(dtype=np.float64))*area,
                  lowered_m3=float((-delta).clip(min=0).sum(dtype=np.float64))*area,
                  emerged_m2=emerged,
                  submerged_m2=submerged,
                  affected_m2=int(np.count_nonzero(np.abs(delta) >= 0.1))*area,
                  greatest_rise=extreme(delta.argmax()) if delta.max() > 0 else None,
                  greatest_fall=extreme(delta.argmin()) if delta.min() < 0 else None)
    if include_field:
        result.update(width=first["width"], height=first["height"], pitch=pitch, origin=first["origin"],
                      delta=base64.b64encode(delta.astype("<f4", copy=False).tobytes()).decode("ascii"))
    return result


def _plant_canopies(survey):
    """Sample crown footprints for the north-up chart."""
    import numpy as np
    w, h, pitch = (survey[k] for k in ("width", "height", "pitch"))
    canopy = np.zeros((h, w), dtype=np.float32)
    crowns = np.zeros((h, w, 3), dtype=np.uint8)
    tints = {"weeping": [197,154,65], "windswept": [72,117,109], "bell": [100,173,174], "shelves": [204,144,60]}
    for plant in survey["plants"]:
        row, col = divmod(plant["cell"], w)
        radius = max(plant["radius"] / pitch, .5)
        reach = math.ceil(radius+0.5)
        y0, y1 = max(0,row-reach), min(h,row+reach+1)
        x0, x1 = max(0,col-reach), min(w,col+reach+1)
        y, x = np.ogrid[y0:y1, x0:x1]
        ox, oz = plant.get("offset_m", (0,0))
        dx, dz = (x-col-ox/pitch)/radius, (y-row-oz/pitch)/radius
        if plant.get("form") == "windswept":
            angle = math.radians(plant["bearing"])
            s, c = math.sin(angle), math.cos(angle)
            d2 = ((-s*dx-c*dz-.42)/.58)**2 + ((c*dx-s*dz)/.52)**2
        else:
            d2 = dx**2 + dz**2
        cap = plant["species"] == "mushroom"
        profile = np.sqrt(np.maximum(0, 1-d2))
        top = np.where(d2 < 1, plant["height"]*((.7+.3*profile) if cap else (.4+.6*profile)), 0)
        current = canopy[y0:y1,x0:x1]
        raised = top > current
        crowns[y0:y1,x0:x1][raised] = tints.get(plant.get("form"), [171,99,62] if cap else [65,103,68])
        current[raised] = top[raised]
    return canopy, crowns


def _plant_shadows(survey, height, x0, z0):
    """Approximate canopy shadows on the receiving terrain from the northwest light."""
    import numpy as np
    pitch = survey["pitch"]
    shadow = np.zeros_like(height)
    for plant in survey["plants"]:
        row, col = divmod(plant["cell"], survey["width"])
        x, z = col - x0, row - z0
        if not (0 <= x < height.shape[1] and 0 <= z < height.shape[0]):
            continue
        root_height = plant.get("ground_m",height[z,x])
        ox, oz = plant.get("offset_m",(0,0))
        x, z = x + ox/pitch, z + oz/pitch
        if "joints" in plant:
            joints = np.frombuffer(base64.b64decode(plant["joints"]), dtype="<f4").reshape(-1,7)
            angle = math.radians(plant["bearing"])
            c, s = math.cos(angle), math.sin(angle)
            sx = x + (c*joints[:,1]+s*joints[:,3]+.67*joints[:,2])/pitch
            sz = z + (c*joints[:,3]-s*joints[:,1]+.51*joints[:,2])/pitch
            # A second height sample displaces the projected boughs and foliage on slopes.
            ix = np.clip(np.rint(sx).astype(int), 0, height.shape[1]-1)
            iz = np.clip(np.rint(sz).astype(int), 0, height.shape[0]-1)
            dy = (root_height-height[iz,ix])/pitch
            sx, sz = sx+.67*dy, sz+.51*dy
            for i, j in enumerate(joints[1:], 1):
                if j[6] < 0:
                    continue
                parent = int(j[0])
                ax, az, bx, bz = sx[parent], sz[parent], sx[i], sz[i]
                r = max(.5, j[4]/pitch)
                leaves = j[5]/pitch
                extent = max(r, leaves)+1
                xs = slice(max(0,math.floor(min(ax,bx)-extent)),min(height.shape[1],math.ceil(max(ax,bx)+extent)))
                ys = slice(max(0,math.floor(min(az,bz)-extent)),min(height.shape[0],math.ceil(max(az,bz)+extent)))
                if xs.start >= xs.stop or ys.start >= ys.stop:
                    continue
                yy,xx=np.ogrid[ys,xs]
                dx,dz=bx-ax,bz-az
                t=np.clip(((xx-ax)*dx+(yy-az)*dz)/max(1e-8,dx*dx+dz*dz),0,1)
                branch=np.clip(r+.7-np.hypot(xx-ax-t*dx,yy-az-t*dz),0,1)*.36
                leaf=np.clip((leaves+.4-np.hypot(xx-bx,yy-bz))/max(.7,leaves*.6),0,1)*.32
                shadow[ys,xs]=np.maximum(shadow[ys,xs],np.maximum(branch,leaf))
            continue
        radius = max(.5, plant["radius"] / pitch)
        above = .72 * plant["height"] / pitch
        reach = math.ceil(radius + above * 1.5)
        ys = slice(max(0, math.floor(z-reach)), min(height.shape[0], math.ceil(z+reach+1)))
        xs = slice(max(0, math.floor(x-reach)), min(height.shape[1], math.ceil(x+reach+1)))
        yy, xx = np.ogrid[ys, xs]
        rise = above + (root_height - height[ys,xs]) / pitch
        distance = np.hypot(xx-x-.67*rise, yy-z-.51*rise) / radius
        canopy = np.clip((1.1-distance)*2.1, 0, 1) * (rise > 0)
        contact = np.clip(1 - np.hypot(xx-x, yy-z) / max(.7, radius*.29), 0, 1)
        shadow[ys,xs] = np.maximum(shadow[ys,xs], np.maximum(.33 * canopy, .48 * contact))
    return shadow


def _registered_frames(frames):
    frames = tuple(frames)
    if not frames:
        raise ValueError("Supply at least one survey")
    keys = ("width", "height", "pitch", "origin")
    if any(frame[key] != frames[0][key] for frame in frames[1:] for key in keys):
        raise ValueError("Survey grids differ between stages")
    return frames


def _crop_bounds(survey, bounds, margin=0):
    indices = []
    for low, high, origin, size in zip(bounds[:2], bounds[2:], survey["origin"],
                                       (survey["width"], survey["height"])):
        pitch = survey["pitch"]
        if not (math.isfinite(low) and math.isfinite(high) and low < high
                and low < origin+size*pitch and high > origin):
            raise ValueError("Crop must intersect the survey and have positive extent")
        # A section of a single survey cell still needs two terrain samples to draw a slope.
        first = max(0, min(size-2, math.floor((low-origin)/pitch)-margin))
        last = min(size-1, max(first+1, math.ceil((high-origin)/pitch)+margin))
        indices.append((first, last))
    (x0, x1), (z0, z1) = indices
    return x0, z0, x1, z1


def _footprint(passes):
    return tuple(op(p[axis]+sign*p["radius"] for p in passes)
                 for op, sign in ((min, -1), (max, 1)) for axis in ("x", "z"))


def _series_crop(frames, bounds):
    survey = frames[0]
    if bounds is not None:
        if len(bounds) != 4:
            raise ValueError("Crop is (xmin, zmin, xmax, zmax) in metres")
        return _crop_bounds(survey, bounds)
    passes = [p for frame in frames for p in frame.get("recipe", {}).get("passes", ())]
    if passes and all(p["radius"] > 0 for p in passes):
        local = _footprint(passes)
        ox, oz = survey["origin"]
        pitch = survey["pitch"]
        if (local[0] < ox+survey["width"]*pitch and local[2] > ox and
                local[1] < oz+survey["height"]*pitch and local[3] > oz):
            return _crop_bounds(survey, local, margin=2)
    return 0, 0, survey["width"]-1, survey["height"]-1


def _placements(survey, elev, crop):
    x0,z0,x1,z1 = crop
    pitch = survey["pitch"]
    result = []
    for plant in survey.get("plants", ()):
        row, col = divmod(plant["cell"], survey["width"])
        if x0 <= col <= x1 and z0 <= row <= z1:
            ox, oz = plant.get("offset_m", (0,0))
            x = (col-(x0+x1)/2)*pitch + ox
            z = (row-(z0+z1)/2)*pitch + oz
            result.append((plant, x, plant.get("ground_m", elev[plant["cell"]]), z))
    return result


class _SurveyRoof:
    """Vectorized lookup of column tops in the native survey's sparse, ordered strips."""
    def __init__(self, survey):
        import numpy as np
        from .contact_mesh import contact_records
        self.ox, self.oz = survey["origin"]
        self.pitch = survey["pitch"]
        self.width = survey["width"]
        self.height = survey["height"]
        self.elevation = np.asarray(floats(survey["elevation"])).reshape(self.height, self.width)
        raw = np.asarray(floats(survey.get("terrain_detail", "")))
        # A strip is a Z interval in one parent. Each of its X intervals is an
        # override; omitted intervals retain the parent column's elevation.
        strips = {}
        rectangles = []
        for cell, x0, z0, x1, z1, roof, _ in contact_records(self.width, self.height, self.pitch, raw):
            row, col = divmod(cell, self.width)
            if roof == self.elevation[row, col]:
                continue
            strips.setdefault((cell, z0, z1), []).append((x0, x1, roof))
            west, north = self.ox+col*self.pitch, self.oz+row*self.pitch
            rectangles.append((west+x0,north+z0,west+x1,north+z1,roof))
        self.rectangles = np.asarray(rectangles).reshape(-1,5)
        zs, ze, xs, xe, roofs = [], [], [], [], []
        for strip, ((cell, z0, z1), contacts) in enumerate(sorted(strips.items())):
            zs.append(cell + z0/self.pitch)
            ze.append(cell + z1/self.pitch)
            for x0, x1, roof in sorted(contacts):
                xs.append(strip + x0/self.pitch)
                xe.append(strip + x1/self.pitch)
                roofs.append(roof)
        self.z_start, self.z_end = np.asarray(zs), np.asarray(ze)
        self.x_start, self.x_end, self.roofs = np.asarray(xs), np.asarray(xe), np.asarray(roofs)

    def __call__(self, x, z):
        import numpy as np
        u = np.clip((np.asarray(x)-self.ox)/self.pitch,0,np.nextafter(float(self.width),0))
        v = np.clip((np.asarray(z)-self.oz)/self.pitch,0,np.nextafter(float(self.height),0))
        col, row = u.astype(int), v.astype(int)
        base = self.elevation[row,col]
        if not len(self.roofs):
            return base
        z_key = row*self.width + col + (v-row)
        strip = np.searchsorted(self.z_start, z_key, side="right")-1
        x_key = strip + (u-col)
        idx = np.searchsorted(self.x_start, x_key, side="right")-1
        hit = (strip>=0) & (z_key<self.z_end[strip]) & (idx>=0) & (x_key<self.x_end[idx])
        return np.where(hit, self.roofs[idx], base)

    def projected_range(self, crop, ca, sa, projection):
        """Vertical extent of the exposed roofs, clipped to this camera's crop."""
        import numpy as np
        c0,r0,c1,r1 = crop
        west, north = self.ox+(c0+.5)*self.pitch, self.oz+(r0+.5)*self.pitch
        east, south = self.ox+(c1+.5)*self.pitch, self.oz+(r1+.5)*self.pitch
        xs,zs,xe,ze,y = self.rectangles.T
        visible = (xe>west) & (xs<east) & (ze>north) & (zs<south)
        if not visible.any():
            return math.inf,-math.inf
        cx,cz = (west+east)/2, (north+south)/2
        xs,xe = (np.clip(edge[visible],west,east)-cx for edge in (xs,xe))
        zs,ze = (np.clip(edge[visible],north,south)-cz for edge in (zs,ze))
        y = np.maximum(0,y[visible])*projection
        near = np.maximum(sa*xs,sa*xe) + np.maximum(ca*zs,ca*ze)
        far = np.minimum(sa*xs,sa*xe) + np.minimum(ca*zs,ca*ze)
        return float(np.min(.52*far-y)), float(np.max(.52*near-y))


def _surface_mesh(survey,crop, native=False):
    from .world_mesh import surface_vertices
    x0,z0,x1,z1=crop
    pitch=survey["pitch"]
    ox,oz=survey["origin"]
    rx,rz=(x1-x0)*pitch/2,(z1-z0)*pitch/2
    center=(ox+(x0+x1+1)*pitch/2,0,oz+(z0+z1+1)*pitch/2)
    return surface_vertices(survey,center,(-rx,-rz,rx,rz),ground_mode="native" if native else "plate")


def _projected_bounds(terrain, pitch, placements, ca, sa, projection, surface=None, roof=None, crop=None):
    import numpy as np
    nz, nx = terrain.shape
    rx, rz = (nx-1)*pitch/2, (nz-1)*pitch/2
    zz, xx = np.ogrid[-rz:rz:complex(nz), -rx:rx:complex(nx)]
    ys = (xx*sa+zz*ca)*.52 - terrain*projection
    ymin, ymax = float(ys.min()), float(ys.max())
    if roof is not None:
        low, high = roof.projected_range(crop,ca,sa,projection)
        ymin, ymax = min(ymin,low), max(ymax,high)
    half_u = abs(ca)*rx+abs(sa)*rz
    for plant, x, ground, z in placements:
        ymin = min(ymin, .52*(sa*x+ca*z-plant["radius"]) - (ground+plant["height"])*projection)
        half_u = max(half_u, abs(x*ca-z*sa) + plant["radius"])
    if surface is not None and len(surface):
        x,y,z=surface[:,:3].T
        cols=np.clip(np.rint(x/pitch+(nx-1)/2).astype(int),0,nx-1)
        rows=np.clip(np.rint(z/pitch+(nz-1)/2).astype(int),0,nz-1)
        exposed=y>=terrain[rows,cols]
        if exposed.any():
            x,y,z=x[exposed],y[exposed],z[exposed]
            screen_y=.52*(sa*x+ca*z)-projection*y
            ymin,ymax=min(ymin,float(screen_y.min())),max(ymax,float(screen_y.max()))
            half_u=max(half_u,float(abs(ca*x-sa*z).max()))
    return half_u, ymin, ymax


def _graded_land(survey):
    return any("structures_started" in budget and budget.get("moved_m3",0)>0
               for group in ("budgets","strokes_applied") for budget in survey.get(group, ()))


def plate_series(frames, *, bounds=None, palette="lichen", azimuth=35, exaggeration=2.4,
                 native_ground=False, transect=None):
    """Chronological oblique PNGs with a locked orthographic camera.

    The crop encloses all positive-radius passes, or the whole grid for a regional
    process. Override it with world metres (xmin, zmin, xmax, zmax). All stages'
    ground, water and visible plant crowns contribute to the camera fit.
    """
    import numpy as np
    frames = _registered_frames(frames)
    crop = _series_crop(frames, bounds)
    x0,z0,x1,z1 = crop
    angle = math.radians(azimuth)
    extents = []
    surfaces = []
    native_ground = native_ground or any(_graded_land(f) for f in frames)
    roofs = [_SurveyRoof(f) if native_ground or f.get("terrain_detail") else None for f in frames]
    if any(roof is not None and len(roof.roofs) for roof in roofs):
        native_ground = True
        roofs = [roof if roof is not None else _SurveyRoof(f) for roof,f in zip(roofs,frames)]
    elif not native_ground:
        roofs = [None]*len(frames)
    for frame, roof in zip(frames, roofs):
        shape = (frame["height"], frame["width"])
        elev = np.asarray(floats(frame["elevation"]))
        height = elev.reshape(shape)[z0:z1+1,x0:x1+1]
        terrain = np.maximum(0, height)
        if frame.get("water"):
            depth = np.asarray(floats(frame["water"])).reshape(shape)[z0:z1+1,x0:x1+1]
            terrain = np.maximum(terrain, height + depth)
        surfaces.append(_surface_mesh(frame,crop,native_ground))
        extents.append(_projected_bounds(terrain, frame["pitch"], _placements(frame, elev, crop),
                                         math.cos(angle), math.sin(angle), .85*exaggeration,
                                         surfaces[-1],roof,crop))
    widths, lows, highs = zip(*extents)
    camera = max(widths), min(lows), max(highs)
    return [_render_plate(frame, palette, azimuth, exaggeration, crop, camera, mesh, roof, transect)
            for frame, mesh, roof in zip(frames, surfaces, roofs)]


def plate(survey, palette="lichen", azimuth=35, exaggeration=2.4):
    return _render_plate(survey, palette, azimuth, exaggeration)


def _render_plate(survey, palette, azimuth, exaggeration, crop=None, camera=None,surface=None,roof=None,
                  transect=None):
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
    if crop is not None:
        x0,z0,x1,z1 = crop
    elif survey.get("model") == "workbench" and local:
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
    ground = mix(ground, cut, 0.31*(soils==7))
    ground = mix(ground, paper, 0.42*(soils==5) + 0.68*(soils==9))
    ground = mix(sand,ground,terrain/4.5)
    # Keep exposed lava distinct down to the waterline. The surveyed material
    # already accounts for burial; beach, plant and water layers follow below.
    ground[soils == 6] = (68, 71, 78)
    ground[soils == 1] = sand
    ground[soils == 10] = (166, 162, 155)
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
    if survey.get("beach_sand"):
        deposited = np.asarray(floats(survey["beach_sand"])).reshape(h,w)[z0:z1+1,x0:x1+1]
        colors = mix(colors, sand, np.minimum(1, deposited*2)*np.clip(1+height/4,0,1))
    if survey.get("herbs"):
        grassy = np.asarray(floats(survey["herbs"])).reshape(h,w)[z0:z1+1,x0:x1+1]
        colors = mix(colors, np.array([93,133,67]), grassy * .84)
    if survey.get("flowers"):
        bloom = np.asarray(floats(survey["flowers"])).reshape(h,w)[z0:z1+1,x0:x1+1]
        colors = mix(colors, np.array([238,150,192]), bloom)
    if survey.get("plants"):
        colors *= 1 - _plant_shadows(survey, height, x0, z0)[...,None]
    # Orthographic height-field scan. The nearest visible strip in each pixel
    # column occludes the surfaces behind it. Bilinear samples preserve ridges
    # without projecting a block of flat paint for every survey cell.
    ca,sa = math.cos(angle),math.sin(angle)
    rx,rz = (nx-1)*pitch/2,(nz-1)*pitch/2
    half_u,half_v = abs(ca)*rx+abs(sa)*rz,abs(sa)*rx+abs(ca)*rz
    projection = 0.85*exaggeration
    placements = _placements(survey, elev, (x0,z0,x1,z1))
    if surface is None:
        graded = _graded_land(survey)
        if graded or survey.get("terrain_detail"):
            roof = _SurveyRoof(survey)
            if not graded and not len(roof.roofs):
                roof = None
        surface = _surface_mesh(survey,(x0,z0,x1,z1),roof is not None)
    if camera is None:
        half_u, ymin, ymax = _projected_bounds(terrain, pitch, placements, ca, sa, projection,
                                              surface,roof,(x0,z0,x1,z1))
    else:
        half_u, ymin, ymax = camera
    width,height_px = 1120,620
    scale = min((width-60)/(2*half_u),(height_px-76)/max(1,ymax-ymin))
    mid_y = (height_px-16)/2-(ymin+ymax)*scale/2
    screen = np.empty((height_px,width,3),np.uint8)
    screen[:] = paper
    axis = (np.arange(width)+0.5-width/2)/scale
    horizon = np.full(width,height_px,dtype=int)
    depths = np.full((height_px, width), -np.inf, dtype=np.float32) if placements or len(surface) or transect else None
    step = min(pitch*0.5,1.0/(0.52*scale))
    from .world_mesh import _surface_height
    ox, oz = survey["origin"]
    center_x, center_z = ox+(x0+x1+1)*pitch/2, oz+(z0+z1+1)*pitch/2
    if roof:
        cell_water = np.maximum(0,height+depth) if survey.get("water") else None
        def surface_at(x, z):
            land = np.maximum(0, roof(x+center_x,z+center_z))
            if cell_water is None:
                return land
            col = np.clip(np.floor(x/pitch+nx/2).astype(int),0,nx-1)
            row = np.clip(np.floor(z/pitch+nz/2).astype(int),0,nz-1)
            return np.where(wet[row,col],np.maximum(land,cell_water[row,col]),land)
        wet = depth>0 if cell_water is not None else None
    else:
        def surface_at(x, z):
            return _surface_height(terrain,pitch,x,z)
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
        metres = surface_at(cx*pitch-rx,cz*pitch-rz) if roof else interpolate(terrain,a,b)
        y = np.clip(np.rint(mid_y+(depth*0.52-metres*projection)*scale),0,height_px-18).astype(int)
        first = horizon[ix]==height_px
        if first.any():
            for dy in range(1,17):
                screen[y[first]+dy,ix[first]] = cut*(0.78+0.15*(dy<4)+0.06*(dy%7<3)) + paper*0.10
                if depths is not None:
                    depths[y[first]+dy,ix[first]]=depth
            horizon[ix[first]] = y[first]+1
        color = interpolate(colors,a[:,None],b[:,None])
        pigment = np.sin(cx*2.7+cz*0.77+np.sin(cz*1.6))*1.6
        contours = (metres>3)*np.maximum(0,1-np.abs((metres+2.5)%5-2.5)/0.28)
        color = np.clip(color+pigment[:,None]-contours[:,None]*5,0,255).astype(np.uint8)
        span = horizon[ix]-y
        for dy in range(max(0,int(span.max()))):
            visible = span>dy
            ink = color[visible]
            if roof and dy>0:
                ink = ink*.76
            screen[y[visible]+dy,ix[visible]] = ink
            if depths is not None:
                depths[y[visible]+dy,ix[visible]] = depth
        horizon[ix] = np.minimum(horizon[ix],y)
    if transect:
        northing,(west,east) = transect
        x = np.linspace(west,east,max(2,math.ceil((east-west)*scale*2)))-center_x
        z = np.full_like(x,northing-center_z)
        d = x*sa+z*ca
        ix = np.rint(width/2+scale*(ca*x-sa*z)).astype(int)
        iy = np.rint(mid_y+scale*(.52*d-projection*surface_at(x,z))).astype(int)
        on_plate = (ix>=0)&(ix<width)&(iy>=0)&(iy<height_px)
        dash = (np.arange(len(x))//10)%2==0
        ix,iy,d = ix[on_plate&dash],iy[on_plate&dash],d[on_plate&dash]
        visible = d >= depths[iy,ix]-2/scale
        screen[iy[visible],ix[visible]] = (33,69,72)
    if len(surface):
        from .world_mesh import cast_shadows,paint_triangles
        cast_shadows(screen,depths,surface,surface_at,ca,sa,scale,mid_y,projection)
        paint_triangles(screen,depths,surface,ca,sa,scale,mid_y,projection,ground=surface_at)
    if placements:
        from .plant_meshes import paint_plants
        paint_plants(screen, depths, placements, ca, sa, scale, mid_y, projection)
    result = io.BytesIO()
    Image.fromarray(screen).save(result,format="PNG")
    return result.getvalue()


_SECTION_COLORS = dict(sky="#faf7ec", rock="#95866c", air="#e7dcb8",
                       water="#4e8d9f", basalt="#646070", mineral="#925ca8", timber="#805333")


def _cut_faces(triangles, z):
    """Clip world-space triangles to one east-west survey plane."""
    for a,b,c in triangles:
        hits = []
        for p,q in ((a,b),(b,c),(c,a)):
            if min(p[2],q[2]) <= z < max(p[2],q[2]):
                t = (z-p[2])/(q[2]-p[2])
                hits.append((p[0]+t*(q[0]-p[0]), p[1]+t*(q[1]-p[1])))
        if len(hits)==2:
            yield hits


def _structure_slice(survey, z, earthworks):
    structures = [s for s in survey.get("settlements",{}).get("structures",())
                  if (earthworks or s["kind"]=="refuge")
                  and abs(s["z"]-z) <= math.hypot(s["width_m"],s["length_m"])/2]
    routes = [r for r in survey.get("settlements",{}).get("routes",()) if earthworks and r["points"]
              and min(p[2] for p in r["points"])-r["width_m"]/2 <= z <= max(p[2] for p in r["points"])+r["width_m"]/2]
    if not structures and not routes:
        return []
    import numpy as np
    from .settlement_mesh import features
    subset = dict(survey,settlements={"structures":structures,"routes":routes})
    cut = []
    for _,origin,vertices in features(subset):
        triangles = vertices[:,:3].astype(np.float64).reshape(-1,3,3) + origin
        cut.extend(_cut_faces(triangles,z))
    return cut


def _mineral_slice(survey, z):
    """Intersect the deposited host horizon and real prism faces at the cut plane."""
    minerals = survey.get("minerals", {})
    ox, oz = survey["origin"]
    pitch, width = survey["pitch"], survey["width"]
    bands = []
    for cell, base, half, slope, nx, nz in minerals.get("seams", ()):
        x, start = ox + cell % width * pitch, oz + (cell // width) * pitch
        if start <= z < start + pitch:
            mid = base + slope * nz * (z-start-pitch/2)
            a, b = mid-slope*nx*pitch/2, mid+slope*nx*pitch/2
            bands.append([(x,a-half),(x+pitch,b-half),(x+pitch,b+half),(x,a+half)])
    return bands, list(_cut_faces((tri[:3] for tri in minerals.get("triangles",())),z))


def _section_layers(survey, z, xmin, xmax):
    """Native row intervals, followed by overriding subcell contacts and wet compartments."""
    width, pitch = survey["width"], survey["pitch"]
    ox, oz = survey["origin"]
    row = math.floor((z-oz)/pitch)
    slice_z = z-oz-row*pitch
    c0 = max(0, math.floor((xmin-ox)/pitch))
    c1 = min(width, math.ceil((xmax-ox)/pitch))
    start, stop = row*width+c0, row*width+c1
    surface = floats(survey["elevation"])[start:stop]
    roofs = list(surface)
    bands = []
    records = iter(floats(survey.get("sections", "")))
    for cell, roof, lo, hi, material in zip(records, records, records, records, records, strict=True):
        i = int(cell)
        if start <= i < stop:
            roofs[i-start] = roof
            x = ox + (i % width)*pitch
            bands.append((x, x+pitch, lo, min(hi, roof), "air" if material < 0 else "basalt"))

    layers = []
    for col, roof in enumerate(roofs, c0):
        x = ox+col*pitch
        layers.append((x, x+pitch, None, roof, "rock"))
    layers.extend(bands)
    if survey.get("terrain_detail"):
        from .dcc import _contact_records
        for i, x0, z0, x1, z1, roof, caves in _contact_records(survey):
            if start <= i < stop and z0 <= slice_z < z1:
                x = ox+(i%width)*pitch
                layers.append((x+x0, x+x1, None, None, "sky"))
                layers.append((x+x0, x+x1, None, roof, "rock"))
                for lo, hi in caves:
                    layers.append((x+x0, x+x1, lo, hi, "air"))

    wet_cells = set()
    pools = iter(floats(survey.get("water_detail", "")))
    for cell, x0, z0, x1, z1, floor, head, _ in zip(pools, pools, pools, pools, pools, pools, pools, pools, strict=True):
        i = int(cell)
        if start <= i < stop:
            wet_cells.add(i)
            if z0 <= slice_z < z1 and floor < head:
                x = ox+(i%width)*pitch
                layers.append((x+x0, x+x1, floor, head, "water"))
    if survey.get("water"):
        depths = floats(survey["water"])[start:stop]
        for offset, depth in enumerate(depths):
            if depth > 0 and start+offset not in wet_cells:
                x = ox+(c0+offset)*pitch
                layers.append((x, x+pitch, surface[offset], surface[offset]+depth, "water"))
    return [layer for layer in layers if layer[0] < xmax and layer[1] > xmin]


def section_series(frames, *, z=None, x_bounds=None, elevation_bounds=None, earthworks=False):
    images, _ = framed_section_series(frames, z=z, x_bounds=x_bounds,
                                      elevation_bounds=elevation_bounds, earthworks=earthworks)
    return images


def framed_section_series(frames, *, z=None, x_bounds=None, elevation_bounds=None, earthworks=False):
    """Registered east-west PNG sections with metre axes and a shared elevation range.

    Defaults to the first karst pass's northing or the survey centre, and the same
    horizontal footprint policy as plate_series. Adaptive terrain and pond records
    retain their physical widths, heights and separate stacked intervals.
    """
    from PIL import Image, ImageDraw, ImageFont, ImageChops, ImageColor
    frames = _registered_frames(frames)
    first = frames[0]
    ox, oz = first["origin"]
    pitch = first["pitch"]
    if z is None:
        passes = [p for f in frames for p in f.get("recipe", {}).get("passes", ())]
        z = next((p["z"] for kind in ("crystal", "karst") for p in passes if p.get("kind")==kind),
                 oz+first["height"]*pitch/2)
    if not oz <= z < oz + first["height"]*pitch:
        raise ValueError("Section northing must fall inside the survey")
    if x_bounds is None:
        x0, _, x1, _ = _series_crop(frames, None)
        xmin, xmax = ox+x0*pitch, ox+(x1+1)*pitch
    else:
        xmin, xmax = x_bounds
        if not ox <= xmin < xmax <= ox + first["width"]*pitch:
            raise ValueError("Section x bounds must be ordered and inside the survey")
    stages = [_section_layers(frame, z, xmin, xmax) for frame in frames]
    minerals = [_mineral_slice(frame, z) for frame in frames]
    buildings = [_structure_slice(frame,z,earthworks) for frame in frames]
    heights = [v for layers in stages for _, _, lo, hi, _ in layers for v in (lo, hi) if v is not None]
    heights.extend(y for bands, edges in minerals for shape in (*bands,*edges)
                   for x,y in shape if xmin <= x <= xmax)
    if earthworks:
        heights.extend(y for faces in buildings for edge in faces for x,y in edge if xmin <= x <= xmax)
    floor, ceiling = min(heights), max(heights)
    margin = max(2, (ceiling-floor)*.09)
    floor, ceiling = floor-margin, ceiling+margin
    if elevation_bounds is not None:
        floor,ceiling = elevation_bounds
        if not (math.isfinite(floor) and math.isfinite(ceiling) and floor<ceiling):
            raise ValueError("Section elevation bounds must be finite and increasing")
    left, top, right, bottom = 85, 97, 1060, 541
    def sx(x):
        return round(left+(x-xmin)/(xmax-xmin)*(right-left))
    def sy(y):
        return round(bottom-(y-floor)/(ceiling-floor)*(bottom-top))

    def profile(layers):
        import numpy as np
        # Sample the centre of each plot pixel from the native interval stream.
        xs = xmin + (np.arange(right-left)+.5)*(xmax-xmin)/(right-left)
        ys = np.full(xs.shape, np.nan)
        for a,b,_,roof,tag in layers:
            if tag=="rock":
                start, end = xs.searchsorted((a,b))
                ys[start:end] = roof
        return ys
    try:
        title_font = ImageFont.truetype("DejaVuSans.ttf", 23)
        font = ImageFont.truetype("DejaVuSans.ttf", 15)
    except OSError:
        title_font = font = ImageFont.load_default()

    result = []
    starting_profile = profile(stages[0]) if earthworks else None
    for layers, (bands, edges), structure in zip(stages, minerals, buildings, strict=True):
        image = Image.new("RGB", (1120,620), "#f1eddc")
        draw = ImageDraw.Draw(image)
        ink = "#304039"
        name = "Hillside section" if earthworks else "Geological section"
        draw.text((left,18), f"{name} at Z = {z:.1f} m", fill=ink, font=title_font)
        draw.text((left,62), "Elevation (m)", fill=ink, font=font)
        draw.rectangle((left,top,right-1,bottom), fill=_SECTION_COLORS["sky"])
        for xa, xb, lo, hi, material in layers:
            x0, x1 = max(left,sx(xa)), min(right,sx(xb))
            y0 = max(top,sy(ceiling if hi is None else hi))
            y1 = min(bottom,sy(floor if lo is None else lo))
            if x1 > x0 and y1 >= y0:
                draw.rectangle((x0,y0,x1-1,y1), fill=_SECTION_COLORS[material])
        if bands or edges:
            rock = ImageColor.getrgb(_SECTION_COLORS["rock"])
            mask = Image.new("L",image.size)
            mask_draw = ImageDraw.Draw(mask)
            for quad in bands:
                mask_draw.polygon([(sx(x),sy(y)) for x,y in quad], fill=255)
            # The vein replaces host rock. The fissure stays open around its prism tips.
            host = ImageChops.difference(image,Image.new("RGB", image.size, rock)).convert("L").point(lambda p: 255 if p==0 else 0)
            image.paste(_SECTION_COLORS["mineral"], (0,0,*image.size), ImageChops.multiply(host,mask))
        if earthworks:
            for dx,(old,new) in enumerate(zip(starting_profile,profile(layers))):
                if math.isfinite(old) and math.isfinite(new):
                    a,b = sy(old),sy(new)
                    if a!=b:
                        draw.line((left+dx,a,left+dx,b),fill="#bb775b" if new<old else "#779976")
                    draw.point((left+dx,b),fill=ink)
        if edges or structure:
            detail = image.crop((left,top,right,bottom))
            detail_draw = ImageDraw.Draw(detail)
            for kind,faces in (("mineral",edges),("timber",structure)):
                for face in faces:
                    detail_draw.line([(sx(x)-left,sy(y)-top) for x,y in face],
                                     fill=_SECTION_COLORS[kind],width=2)
            image.paste(detail,(left,top))
        draw.line((left,top,left,bottom,right,bottom), fill=ink)
        for i in range(5):
            x = xmin+(xmax-xmin)*i/4
            y = floor+(ceiling-floor)*i/4
            draw.line((sx(x),bottom,sx(x),bottom+4), fill=ink)
            draw.text((sx(x),bottom+8), f"{x:,.1f}", fill=ink, font=font, anchor="mt")
            draw.line((left-4,sy(y),left,sy(y)), fill=ink)
            draw.text((left-8,sy(y)), f"{y:,.1f}", fill=ink, font=font, anchor="rm")
        draw.text(((left+right)//2,bottom+36), "X (m)", fill=ink, font=font, anchor="mt")
        legend = [("rock", "Rock"), ("air", "Cavity"), ("water", "Water"), ("basalt", "Lava")]
        if any(b or e for b,e in minerals):
            legend.append(("mineral","Crystal"))
        if any(buildings):
            legend.append(("timber","Structure" if earthworks else "Refuge"))
        if earthworks:
            legend = [("rock","Ground"),("#bb775b","Cut"),("#779976","Fill"),("timber","Structure")]
        for i, (material, name) in enumerate(legend):
            x = right-(len(legend)-i)*90
            draw.rectangle((x,65,x+13,78), fill=_SECTION_COLORS.get(material,material))
            draw.text((x+19,62), name, fill=ink, font=font)
        out = io.BytesIO()
        image.save(out, format="PNG")
        result.append(out.getvalue())
    view = dict(mode="section", layer="relief", point=[float((xmin+xmax)/2),float(z)],
                span_m=float(xmax-xmin), elevation_range=[float(floor),float(ceiling)])
    return result, view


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
    for field, tint in (("beach_sand", [223,203,151]), ("herbs", [87,127,64]), ("flowers", [238,150,192])):
        if field in survey:
            layer = np.asarray(floats(survey[field])).reshape(h,w)
            pixels += (tint - pixels)*np.clip(layer,0,1)[...,None]
    if survey.get("plants"):
        canopy, crowns = _plant_canopies(survey)
        pixels[canopy>0] = crowns[canopy>0]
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
    built = survey.get("settlements", {})
    if built:
        # Native X/Z remain in metres in this layer, including imported origins.
        layer = ET.SubElement(svg,"g",transform=f"translate(0 52) scale({scale/pitch}) translate({-ox} {-oz})")
        for r in built.get("routes", ()):
            cave = r["kind"]=="cave_path"
            pts = r["points"][:1] if cave else r["points"]
            if cave and pts:
                ET.SubElement(layer,"circle",cx=str(pts[0][0]),cy=str(pts[0][2]),r="2",fill="#624b38")
            elif pts:
                pending = r.get("grading",{}).get("ready") is False
                ET.SubElement(layer,"polyline",points=" ".join(f"{x},{z}" for x,_,z in pts),
                              fill="none",stroke="#715643" if r["kind"]=="bridge" else "#b08f6b",
                              **{"stroke-width":str(1 if pending else r["width_m"]),
                                 "stroke-opacity":str(1-.65*r["damage"]), "data-feature-id":r["id"]},
                              **({"stroke-dasharray":"3 2"} if pending else {}))
        for b in built.get("structures", ()):
            if b["kind"]=="refuge":
                continue
            bw,bl = b["width_m"],b["length_m"]
            transform = f'translate({b["x"]} {b["z"]}) rotate({b["bearing"]})'
            color = {"field":"#9d9651","quay":"#846d54","pier":"#926e4e",
                     "tower":"#766f62","storehouse":"#66675e"}.get(b["kind"],"#935f48")
            if b.get("crop",{}).get("kind")=="vine":
                color="#566d41"
            attrs = {"transform":transform,"fill":color if b["stage"]==2 else "#ab9275",
                     "opacity":str(1-.55*b["damage"]),"data-feature-id":b["id"]}
            if b.get("grading",{}).get("ready") is False:
                attrs.update(fill="none", stroke="#765938", **{"stroke-dasharray":"2 2"})
            if b["kind"] in ("fishing_boat","cargo_boat"):
                ET.SubElement(layer,"ellipse",cx="0",cy="0",rx=str(bw/2),ry=str(bl/2),**attrs)
            else:
                ET.SubElement(layer,"rect",x=str(-bw/2),y=str(-bl/2),width=str(bw),height=str(bl),**attrs)
    for pin in survey["regions"]:
        x = (pin["x"] - ox) * scale / pitch
        y = (pin["z"] - oz) * scale / pitch
        if 0 <= x < 960 and 0 <= y < h * scale:
            label(round(x, 2), round(52 + y, 2), pin["name"], 14)
    label(16, round(bottom + 25, 2), f"↑ N   ·   {w * pitch:g} × {h * pitch:g} m", 16)
    return ET.tostring(svg, encoding="unicode")
