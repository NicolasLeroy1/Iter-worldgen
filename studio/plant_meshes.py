"""Shared unit-height botanical meshes for the orbit view and glTF instances."""
import base64
from functools import lru_cache
import gzip
import json
import math
import random

import numpy as np

from .tree_mesh import mesh as tree_mesh


class Mesh:
    def __init__(self):
        self.faces = []
        self.colors = []

    def rings(self, levels, sides, colors, phase=0, lobes=0):
        """Join horizontal rings (x, y, z, radius X, radius Z); zero radii close a tip."""
        rings = []
        for x, y, z, rx, rz in levels:
            ring = []
            for side in range(sides):
                angle = phase + math.tau * side / sides
                modulation = 1 + lobes * math.sin(3 * angle + 1.4) + lobes * 0.6 * math.cos(5 * angle)
                ring.append((x + rx * math.cos(angle) * modulation, y, z + rz * math.sin(angle) * modulation))
            rings.append(ring)
        for level, (lower, upper) in enumerate(zip(rings, rings[1:])):
            for i in range(sides):
                j = (i + 1) % sides
                color = colors[level % len(colors)]
                self.faces.extend(((lower[i], upper[i], upper[j]), (lower[i], upper[j], lower[j])))
                self.colors.extend((color, color))

    def vertices(self):
        points = np.asarray(self.faces, dtype=np.float64)
        points[:, :, 1] /= points[:, :, 1].max()
        reach = np.hypot(points[:, :, 0], points[:, :, 2]).max()
        points[:, :, (0, 2)] /= reach
        cross = np.cross(points[:, 1] - points[:, 0], points[:, 2] - points[:, 0])
        lengths = np.linalg.norm(cross, axis=1)
        keep = lengths > 1e-10
        normals = np.repeat((cross[keep] / lengths[keep, None])[:, None, :], 3, axis=1)
        colors = np.repeat(np.asarray(self.colors)[keep, None, :], 3, axis=1)
        return np.concatenate((points[keep], normals, colors), axis=2).astype("<f4").reshape(-1, 9)


def _tree(mesh, rng, stage):
    if stage == 0:
        mesh.rings([(0,0,0,.045,.045),(.04,.48,0,.025,.025),(0,1,0,0,0)], 6, [(.37,.28,.14)])
        for k in range(5):
            angle = 2.4*k
            x, z = math.cos(angle), math.sin(angle)
            y = .4+.1*k
            mesh.rings([(0,y,0,0,0),(.39*x,y+.06,.39*z,.29,.2),
                        (.65*x,y+.15,.65*z,0,0)], 6, [(.31,.52,.24)])
        return
    bark = [(0.34, 0.24, 0.14), (0.40, 0.29, 0.18)]
    mesh.rings([(0, 0, 0, .24, .20), (-.025, .09, .01, .11, .13),
                (.02, .38, 0, .074, .08), (-.04, .65, .025, .055, .05),
                (0, .94, 0, 0, 0)], 10, bark, lobes=.13)
    for k in range(7 if stage == 2 else 3):
        a = k * 2.4 + rng.uniform(-.25, .25)
        dx, dz = math.cos(a), math.sin(a)
        mesh.rings([(.43*dx, 0, .43*dz, .045, .045), (.15*dx, .07, .15*dz, .08, .08),
                    (0, .19, 0, .065, .065)], 6, bark)
    # Scaffold branches fork below overlapping, individually tilted crown lobes.
    for k in range(10 if stage == 2 else 5):
        a = k * 2.4 + rng.uniform(-.25, .25)
        dx, dz = math.cos(a), math.sin(a)
        y = .28 + .037*k
        reach = .65 - .037*k + rng.uniform(-.06,.06)
        mesh.rings([(0,y,0,.065,.065), (.34*dx,y+.10,.34*dz,.045,.045),
                    (reach*dx,y+.24,reach*dz,.018,.018)], 7, bark)
        for side in (-1, 1):
            x = reach*dx - side*.14*dz
            z = reach*dz + side*.14*dx
            mesh.rings([(.34*dx,y+.10,.34*dz,.034,.034), (x,y+.30,z,.014,.014)], 5, bark)
            w = rng.uniform(.26,.39)
            green = rng.uniform(.84,1.14)
            leaves = [(r*green,g*green,b*green) for r,g,b in
                      ((.13,.29,.17),(.21,.41,.21),(.31,.49,.24),(.36,.54,.27))]
            mesh.rings([(x,y+.19,z,0,0), (x,y+.24,z,w*.76,w*.70),
                        (x,y+.33,z,w,w*.91), (x+.03,y+.41,z,w*.67,w*.64),
                        (x+.04,y+.46,z,0,0)], 8, leaves, a, .075)


def _mushroom(mesh, rng, stage):
    if stage == 0:
        mesh.rings([(0,0,0,.33,.32),(0,.22,0,.40,.39),(0,.35,0,.29,.30)],10,[(.83,.73,.60)])
        mesh.rings([(0,.24,0,0,0),(0,.27,0,.65,.63),(0,.58,0,.85,.82),
                    (0,.84,0,.60,.59),(0,1,0,0,0)],12,[(.73,.45,.26),(.77,.35,.19)],lobes=.028)
        return
    lean = rng.uniform(.05,.16)
    mesh.rings([(0,0,0,.19,.16),(-lean*.4,.11,0,.13,.12), (lean,.43,.02,.08,.09),
                (lean,.71,0,.13,.12),(lean,.79,0,.19,.17)], 12,
               [(.73,.65,.49),(.85,.76,.61),(.89,.82,.69)])
    brim = .70 if stage == 2 else .53
    cap = [(.82,.67,.48),(.70,.52,.36),(.88,.58,.34),(.68,.27,.12),(.75,.35,.15),(.8,.42,.18)]
    mesh.rings([(lean,.72,0,0,0),(lean,.71,0,.32,.29),(lean,brim-.02,0,.82,.76),
                (lean,brim,0,.98,.89),(lean,.79,0,.92,.84),(lean,.93,0,.61,.53),
                (lean,1,0,0,0)], 32, cap, lobes=.025)
    # Lamellae radiate from the stalk to the rolled edge, below the cap.
    if stage == 1:
        return
    for k in range(28):
        a = math.tau*k/28
        dx,dz = math.cos(a),math.sin(a)*.92
        mesh.rings([(lean+.67*dx,.665,.67*dz,.018,.018),
                    (lean+.39*dx,.685,.39*dz,.025,.025),
                    (lean+.13*dx,.72,.13*dz,.018,.018)], 4, [(.66,.49,.35)])


def _windswept(mesh, rng, stage):
    """The leading boughs and flat crown all lean toward local north (−Z)."""
    bark = [(.31, .23, .20), (.43, .32, .24)]
    mesh.rings([(0, 0, 0, .13, .14), (.02, .23, .12, .09, .09),
                (-.05, .49, -.09, .065, .07), (0, .70, -.39, .041, .04),
                (0, .86, -.72, 0, 0)], 9, bark, lobes=.13)
    for k in range(3 + 3 * stage):
        y = .28 + .048 * k
        x = (-1)**k * rng.uniform(.14, .44)
        z = -.16 - .07 * k + rng.uniform(-.06, .06)
        mesh.rings([(0, y, .12 - .55*y, .052, .052), (x*.68, y+.13, z, .03, .03),
                    (x, y+.24, z-.20, .012, .012)], 7, bark)
        mesh.rings([(x, y+.17, z-.16, 0, 0), (x, y+.23, z-.24, .24, .39),
                    (x, y+.29, z-.29, .30, .43), (x, y+.34, z-.34, .18, .24),
                    (x, y+.37, z-.35, 0, 0)], 10,
                   [(.13,.21,.23), (.19,.34,.34), (.29,.47,.42), (.45,.58,.46)], lobes=.08)


def _weeping(mesh, rng, stage):
    bark = [(.30,.19,.16), (.47,.32,.20)]
    mesh.rings([(0,0,0,.20,.16),(.05,.18,0,.12,.10),(-.04,.5,.04,.075,.075),
                (0,.86,0,0,0)], 10, bark, lobes=.14)
    for k in range(3 + stage):
        x, z = math.cos(2.4*k), math.sin(2.4*k)
        mesh.rings([(.43*x,0,.43*z,.035,.035),(.17*x,.09,.17*z,.075,.08),
                    (.02,.26,0,.08,.08)], 7, bark)
    count = 4 + 2 * stage
    for k in range(count):
        a = k * math.tau / count + rng.uniform(-.18, .18)
        x, z = math.cos(a), math.sin(a)
        y = rng.uniform(.53,.82)
        reach = rng.uniform(.39,.66)
        mesh.rings([(0,.27,0,.08,.075),(.30*x,y-.04,.30*z,.048,.045),
                    (reach*x,y+.07,reach*z,.024,.021)], 7, bark)
        mesh.rings([(reach*x,y-.01,reach*z,0,0),(reach*x,y+.07,reach*z,.29,.26),
                    ((reach-.05)*x,y+.16,(reach-.05)*z,.31,.29),(.34*x,y+.25,.34*z,0,0)], 11,
                   [(.44,.32,.13),(.67,.46,.18),(.85,.67,.29)], lobes=.09)
        for strand in range(4 + stage):
            b = a + (strand - (2 + stage)/2) * .15
            dx, dz = math.cos(b), math.sin(b)
            edge = reach + rng.uniform(.06,.18)
            tip = max(.16, y - rng.uniform(.13,.33) * (1 + .18*stage))
            mesh.rings([(dx*(edge+.08),tip,dz*(edge+.08),0,0),
                        (dx*(edge+.025),tip+.07,dz*(edge+.025),.025,.018),
                        (dx*(edge+.045),(tip+y)/2,dz*(edge+.045),.039,.028),
                        (dx*edge,y,dz*edge,.045,.04),
                        (dx*reach,y+.14,dz*reach,0,0)], 6,
                       [(.84,.65,.31),(.73,.51,.18),(.56,.39,.15),(.64,.45,.17)])


def _bell(mesh, rng, stage):
    # Stalk positions, opening height and shell envelope also drive the native
    # fungus material in voxel.rs. All coordinates use measured height/radius.
    mesh.rings([(0,0,0,.18,.18),(-.11,.22,.07,.105,.105),(-.18,.41,.13,.082,.082),
                (-.10,.61,.09,.075,.075),(0,.83,0,.12,.12),(0,.88,0,.13,.13)], 16,
               [(.36,.29,.34),(.51,.42,.42),(.64,.49,.43),(.79,.58,.42),(.86,.61,.41)])
    rim = .40 + .12 * stage
    sides = 96
    angles = [i * math.tau / sides for i in range(sides)]
    folds = [12 * a + .60 * math.sin(3 * a) for a in angles]
    hue = rng.uniform(-.035, .035)
    radii = [0, .19, .40, .59, .74, .83, .88, .92, .95, .97, .985, .995, 1.]

    def ring(u, underside):
        points = []
        for a, fold in zip(angles, folds):
            lobe = .5 + .5 * math.cos(fold)
            reach = u * (.95 + .05 * lobe)
            depth = .060 + .020 * math.sin(3 * a + 1) + .014 * math.cos(5 * a)
            wave = .025 * math.sin(a + .8) * u**2 - depth * lobe**2 * u**3
            if underside:
                # Radial lamellae descend from the supporting stipe to the lip.
                gill = (.5 + .5 * math.cos(2 * fold + .55 * u))**3
                y = rim - .032 + (.85 - rim + .032) * (1 - u**1.4)
                y -= .055 * gill * min(1., 6 * u) * (.35 + .65 * u)
            else:
                y = rim + (1 - rim) * math.sqrt(1 - u*u)
            points.append((reach * math.cos(a), y + wave, reach * math.sin(a)))
        return points

    contour = [(u, True) for u in radii] + [(u, False) for u in reversed(radii)]
    rings = [ring(u, underside) for u, underside in contour]
    for (u, underside), (v, _), inner, outer in zip(contour, contour[1:], rings, rings[1:]):
        for i, fold in enumerate(folds):
            j = (i + 1) % sides
            rib = .5 + .5 * math.cos(fold)
            if u == v:  # The warm, scalloped edge catches light from either side.
                color = (.97, .68 + .12 * rib, .36)
            elif underside:
                gill = .5 + .5 * math.cos(2 * fold + .55 * u)
                color = (.78 + .19 * gill, .43 + .26 * gill, .25 + .15 * gill)
            else:
                margin = min(1., max(0., ((u + v) / 2 - .84) / .16))
                color = (.34 + hue + .12 * rib + .33 * margin, .34 + .09 * rib + .15 * margin,
                         .56 + .09 * rib - .15 * margin)
            mesh.faces.extend(((inner[i], outer[i], outer[j]), (inner[i], outer[j], inner[j])))
            mesh.colors.extend((color, color))


def _shelves(mesh, rng, stage):
    mesh.rings([(0,0,0,.19,.17),(-.06,.24,.02,.14,.12),(.04,.68,0,.08,.08),
                (0,.98,0,0,0)], 11, [(.32,.23,.28),(.48,.30,.27)])
    count = 3 + stage*2
    for k in range(count):
        a = 2.40*k + rng.uniform(-.15,.15)
        y = .2 + .76*k/count
        radius = .60 - .33*k/count
        x, z = math.cos(a)*radius*.73, math.sin(a)*radius*.73
        mesh.rings([(x,y,z,0,0),(x,y+.035,z,radius,radius*.85),
                    (x,y+.062,z,radius*1.04,radius*.89),(x,y+.084,z,radius*.90,radius*.75),
                    (x,y+.12,z,radius*.60,radius*.54),(x,y+.14,z,0,0)], 16,
                   [(.55,.28,.16),(.98,.83,.40),(.86,.43,.13),(.52,.20,.14),(.67,.33,.17)],lobes=.045)


def mesh_key(plant):
    if "joints" in plant:
        return "tree-"+plant["id"] if "id" in plant else f'tree-cell-{plant["cell"]}'
    if plant.get("cap_profile"):
        return f'fruit-{plant["cell"]}-{plant["id"]}'
    return template_key(plant)


def template_key(plant):
    base = f'{plant["species"]}{plant["variant"]}-{plant["stage"]}'
    form = plant.get("form", "natural")
    return base if form == "natural" else f"{base}-{form}"


@lru_cache(maxsize=1)
def plant_meshes():
    shapes = {}
    for name, form, builder in (("tree", "natural", _tree), ("mushroom", "natural", _mushroom),
                                ("tree", "windswept", _windswept), ("tree", "weeping", _weeping),
                                ("mushroom", "bell", _bell), ("mushroom", "shelves", _shelves)):
        for variant in range(2):
            for stage in range(3):
                mesh = Mesh()
                builder(mesh, random.Random(231 + variant), stage)
                key = mesh_key(dict(species=name, form=form, variant=variant, stage=stage))
                shapes[key] = mesh.vertices()
    return shapes


def specimen_mesh(plant, shapes):
    if "joints" in plant:
        return tree_mesh(plant)
    template = shapes[template_key(plant)]
    if not plant.get("cap_profile"):
        return template
    profile=np.asarray(plant["cap_profile"],dtype=float)
    points=template.copy()
    angle=np.mod(np.arctan2(points[:,2].astype(float),points[:,0]),math.tau)
    reach=np.interp(angle*len(profile)/math.tau,np.arange(len(profile)+1),np.r_[profile,profile[0]])
    points[:,0]*=reach
    points[:,2]*=reach
    xyz=points[:,:3].reshape(-1,3,3)
    normals=np.cross(xyz[:,1]-xyz[:,0],xyz[:,2]-xyz[:,0])
    normals/=np.maximum(np.linalg.norm(normals,axis=1,keepdims=True),1e-12)
    points[:,3:6]=np.repeat(normals,3,axis=0)
    return points


@lru_cache(maxsize=1)
def browser_meshes():
    shapes = {key: base64.b64encode(vertices.tobytes()).decode() for key, vertices in plant_meshes().items()}
    return gzip.compress(json.dumps(shapes, separators=(",", ":")).encode(), compresslevel=3, mtime=0)


def paint_plants(screen, depths, placements, ca, sa, scale, mid_y, projection):
    """Project botanical triangles into the terrain print using its depth samples."""
    from PIL import Image, ImageDraw
    shapes = plant_meshes()
    height, width = depths.shape
    for plant, x, y, z in placements:
        vertices = specimen_mesh(plant, shapes)
        angle = math.radians(plant["bearing"])
        c, s = math.cos(angle), math.sin(angle)
        px = x + (c * vertices[:, 0] + s * vertices[:, 2]) * plant["radius"]
        pz = z + (c * vertices[:, 2] - s * vertices[:, 0]) * plant["radius"]
        depth = sa * px + ca * pz
        sx = np.rint(width / 2 + (ca * px - sa * pz) * scale).astype(int)
        sy = np.rint(mid_y + (.52 * depth - (y + vertices[:, 1] * plant["height"]) * projection) * scale).astype(int)
        x0, x1 = max(0, sx.min()), min(width, sx.max() + 1)
        y0, y1 = max(0, sy.min()), min(height, sy.max() + 1)
        if x1 <= x0 or y1 <= y0:
            continue
        tile = Image.new("RGB", (x1 - x0, y1 - y0))
        distance = Image.new("F", tile.size, -math.inf)
        paint, record = ImageDraw.Draw(tile), ImageDraw.Draw(distance)
        triangles = np.column_stack((sx-x0, sy-y0)).reshape(-1, 6).tolist()
        face_depth = depth.reshape(-1, 3).mean(axis=1)
        normal = vertices[::3, 3:6] / [plant["radius"], plant["height"], plant["radius"]]
        normal /= np.linalg.norm(normal, axis=1)[:, None]
        light = (normal[:, 1]*.77 - (c+s)*normal[:, 0]*.45 - (s-c)*normal[:, 2]*.45).clip(0, 1)
        colors = (255 * vertices[::3, 6:] * (.78 + .48*light[:, None])).clip(0, 255).astype(int).tolist()
        for i in np.argsort(face_depth, kind="stable"):
            paint.polygon(triangles[i], fill=tuple(colors[i]))
            record.polygon(triangles[i], fill=float(face_depth[i]))
        distance = np.asarray(distance)
        previous = depths[y0:y1, x0:x1]
        visible = distance > previous
        screen[y0:y1, x0:x1][visible] = np.asarray(tile)[visible]
        previous[visible] = distance[visible]
