"""Tessellate the living internodes delivered by the native growth solver."""
import base64

import numpy as np


def mesh(plant):
    if not isinstance(plant, dict) or any(type(plant.get(k)) not in (int,float) for k in ("height","radius")):
        raise ValueError("A tree needs height and radius in metres")
    try:
        raw = base64.b64decode(plant["joints"], validate=True)
        joints = np.frombuffer(raw, dtype="<f4").reshape(-1, 7).astype(np.float64)
        scale = np.array([plant["radius"], plant["height"], plant["radius"]], dtype=float)
    except (KeyError, TypeError, ValueError) as error:
        raise ValueError("Invalid tree dimensions or internodes") from error
    if (not len(joints) or not np.isfinite(joints).all()
            or np.any(abs(joints[:, 1:]) > 327680) or np.any(joints[:, 4:6] < 0)
            or not np.all(np.isfinite(scale) & (scale >= 1e-15) & (scale <= 32768))):
        raise ValueError("Invalid tree dimensions or internodes")
    parents = joints[:, 0].astype(int)
    if parents[0] != 0 or np.any(parents != joints[:, 0]) or np.any(parents < 0) or np.any(parents[1:] >= np.arange(1, len(joints))):
        raise ValueError("A branch needs an earlier parent")
    p = joints[:, 1:4]
    delta = p[1:] - p[parents[1:]]
    tangent = delta / np.maximum(1e-12, np.linalg.norm(delta, axis=1, keepdims=True))
    axis = np.zeros_like(tangent)
    axis[:, 0] = 1
    axis[np.abs(tangent[:, 0]) > .8] = (0, 0, 1)
    right = np.cross(tangent, axis)
    right /= np.maximum(1e-12, np.linalg.norm(right, axis=1, keepdims=True))
    forward = np.cross(tangent, right)
    sides = 10
    angle = 2*np.pi*np.arange(sides)/sides
    ribs = (1 + .07*np.cos(5*angle) + .05*np.sin(3*angle))[None, :, None]
    ring = (right[:, None]*np.cos(angle)[None,:,None] + forward[:, None]*np.sin(angle)[None,:,None])*ribs
    r = joints[1:, 4]
    base = np.minimum(joints[parents[1:], 4], r*1.65)
    # The collar carries the trunk and all root axes. Its radius is already
    # fitted to the terrain; only secondary limbs use a capped fork radius.
    basal_stem = (parents[1:] == 0) & (joints[1:, 6] == 0)
    base[basal_stem] = joints[0, 4]
    a = p[parents[1:], None] + ring*base[:, None, None]
    b = p[1:, None] + ring*r[:, None, None]
    # Extend tubes into junctions so oblique forks share an enclosed core.
    a -= tangent[:,None]*np.minimum(base*.35, np.linalg.norm(delta,axis=1)*.15)[:,None,None]
    continuing = (parents[1:] > 0) & (joints[parents[1:], 6] == joints[1:, 6])
    a[continuing] = b[parents[1:][continuing]-1]
    # Keep triangle construction in batches as fine twigs increase the output size.
    leaves = np.flatnonzero(joints[:, 5] > 0)
    triangle_count = 2*sides*len(delta) + 2*7*5*len(leaves)
    vertices = np.empty((triangle_count, 3, 9), dtype="<f4")
    written = 0

    def emit(first, second, third, color):
        nonlocal written
        points = np.stack((first, second, third), axis=-2).reshape(-1, 3, 3) / scale
        cross = np.cross(points[:, 1]-points[:, 0], points[:, 2]-points[:, 0])
        length = np.linalg.norm(cross, axis=1)
        keep = length > 0
        count = np.count_nonzero(keep)
        out = vertices[written:written+count]
        out[:, :, :3] = points[keep]
        out[:, :, 3:6] = (cross[keep] / length[keep, None])[:, None]
        out[:, :, 6:] = color.reshape(-1, 3)[keep, None]
        written += count

    batch_size = 512
    ridges = .82 + .19*np.sin(angle*3.1)
    wood = np.where((joints[1:,6] < 0)[:,None], [.51,.335,.20], [.36,.265,.182])
    for offset in range(0, len(delta), batch_size):
        block = slice(offset, offset+batch_size)
        lower, upper = a[block], b[block]
        lower_next, upper_next = np.roll(lower, -1, axis=1), np.roll(upper, -1, axis=1)
        bark = wood[block, None, :]*ridges[None, :, None]
        emit(lower, lower_next, upper_next, bark)
        emit(lower, upper_next, upper, bark)

    gold = plant.get("form") == "weeping"
    palette = np.array([.68,.54,.215] if gold else [.255,.425,.24])
    for offset in range(0, len(leaves), batch_size):
        indices = leaves[offset:offset+batch_size]
        tips = p[indices]
        radii = joints[indices,5]
        direction = tips - p[parents[indices]]
        phase = np.arctan2(direction[:, 2], direction[:, 0])
        for spray in range(5):
            phi = phase + spray*2*np.pi/5
            width = radii*(.43+.09*np.sin(phi*2.1))
            center = tips + radii[:,None]*np.column_stack((.52*np.cos(phi), .18*np.sin(phi*.9), .52*np.sin(phi)))
            angles = phi[:,None] + np.arange(7)[None,:]*2*np.pi/7
            outer = np.stack((np.cos(angles), .13*np.sin(3*angles), np.sin(angles)), axis=2)
            equator = center[:,None] + outer*width[:,None,None]
            above = center + np.column_stack((width*.12,width*.76,width*.08))
            below = center - np.column_stack((width*.08,width*(1.55 if gold else .88),width*.1))
            adjacent = np.roll(equator,-1,axis=1)
            tint = (.90 + .19*np.sin(angles+phi[:,None]*.17))[:,:,None]*palette
            for pole, first, second, light in [(above,adjacent,equator,1.08),(below,equator,adjacent,.75)]:
                emit(np.broadcast_to(pole[:,None],equator.shape), first, second, tint*light)
    return vertices[:written].reshape(-1, 9)
