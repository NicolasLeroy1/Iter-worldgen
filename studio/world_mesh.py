"""Shared triangle transport and plate projection for surveyed surface features."""
import numpy as np

from . import settlement_mesh
from .contact_mesh import clip_polygon


MINERAL_COLORS = {"amethyst": (.65,.39,.77), "quartz": (.78,.85,.87)}
PROP_COLORS = {"boulder": (.42,.40,.38), "deadwood": (.36,.27,.19), "reed": (.44,.52,.26), "outcrop": (.34,.35,.37)}


def prop_features(survey, check_cancel=lambda: None):
    rows = survey.get("props") or ()
    if not rows:
        return
    for record in rows:
        check_cancel()
        kind = record.get("kind", "boulder")
        if kind not in PROP_COLORS:
            continue
        x, y, z = float(record["x"]), float(record["y"]), float(record["z"])
        r = max(0.2, float(record.get("radius_m", 1.0)))
        h = max(0.2, float(record.get("height_m", 1.0)))
        ang = np.radians(float(record.get("bearing", 0.0)))
        ca, sa = np.cos(ang), np.sin(ang)
        color = PROP_COLORS[kind]
        tris = []

        def add_quad(a, b, c, d):
            tris.extend(((a, b, c), (a, c, d)))

        def rot(pt):
            return (pt[0] * ca - pt[2] * sa, pt[1], pt[0] * sa + pt[2] * ca)

        if kind == "deadwood":
            hw, hl, hh = r * 0.22, r, h
            corners = [(-hw, -0.05, -hl), (hw, -0.05, -hl), (hw, -0.05, hl), (-hw, -0.05, hl),
                       (-hw * 0.75, hh, -hl), (hw * 0.75, hh, -hl), (hw * 0.75, hh, hl), (-hw * 0.75, hh, hl)]
            p = [rot(v) for v in corners]
            add_quad(p[4], p[5], p[6], p[7])
            add_quad(p[0], p[1], p[5], p[4])
            add_quad(p[1], p[2], p[6], p[5])
            add_quad(p[2], p[3], p[7], p[6])
            add_quad(p[3], p[0], p[4], p[7])
        elif kind == "reed":
            for k in range(4):
                theta = k * np.pi * 0.5 + 0.3
                ox, oz = r * 0.35 * np.cos(theta), r * 0.35 * np.sin(theta)
                tx, tz = r * 0.45 * np.cos(theta), r * 0.45 * np.sin(theta)
                bw = r * 0.14
                a = rot((ox - bw, -0.05, oz))
                b = rot((ox + bw, -0.05, oz))
                apex = rot((tx, h, tz))
                tris.append((a, b, apex))
                tris.append((b, a, apex))
        else:
            # Boulder / outcrop prism capped asymmetrically.
            sides = 5 if kind == "boulder" else 4
            ring = []
            top_ring = []
            for k in range(sides):
                t = k * 2 * np.pi / sides
                rad = r * (0.85 if kind == "boulder" else (1.1 if k % 2 == 0 else 0.7))
                ring.append(rot((rad * np.cos(t), -0.1, rad * np.sin(t))))
                top_ring.append(rot((rad * 0.58 * np.cos(t + 0.15), h * (0.92 if k % 2 == 0 else 1.05), rad * 0.58 * np.sin(t + 0.15))))
            peak = rot((0.0, h * 1.12, 0.0))
            for k in range(sides):
                nxt = (k + 1) % sides
                add_quad(ring[k], ring[nxt], top_ring[nxt], top_ring[k])
                tris.append((top_ring[k], top_ring[nxt], peak))

        pts = np.asarray(tris, dtype=np.float64)
        normals = np.cross(pts[:, 1] - pts[:, 0], pts[:, 2] - pts[:, 0])
        lengths = np.linalg.norm(normals, axis=1)
        good = lengths > 1e-10
        if not good.any():
            continue
        vertices = np.empty((int(good.sum()), 3, 9), "<f4")
        vertices[:, :, :3] = pts[good]
        vertices[:, :, 3:6] = (normals[good] / lengths[good, None])[:, None, :]
        vertices[:, :, 6:] = color
        yield record, (x, y, z), vertices.reshape(-1, 9)


def mineral_features(survey, check_cancel=lambda: None):
    rows = (survey.get("minerals") or {}).get("triangles", ())
    # Keep one node per mineral, with its own local origin for georeferenced scenes.
    groups = {}
    for row in rows:
        if len(row) != 4 or row[3] not in MINERAL_COLORS:
            raise ValueError("Invalid mineral face")
        groups.setdefault(row[3], []).append(row[:3])
    for name, faces in groups.items():
        check_cancel()
        points = np.asarray(faces, dtype=np.float64)
        if points.shape != (len(faces),3,3) or not np.isfinite(points).all():
            raise ValueError("Invalid mineral vertices")
        origin = points[0,0].copy()
        points -= origin
        normals = np.cross(points[:,1]-points[:,0],points[:,2]-points[:,0])
        lengths = np.linalg.norm(normals,axis=1)
        good = lengths>1e-10
        if not good.any():
            continue
        vertices = np.empty((int(good.sum()),3,9),"<f4")
        vertices[:,:,:3] = points[good]
        vertices[:,:,3:6] = (normals[good]/lengths[good,None])[:,None,:]
        vertices[:,:,6:] = MINERAL_COLORS[name]
        yield {"id":name,"kind":name}, tuple(origin), vertices.reshape(-1,9)


def _clip_footprint(vertices,bounds):
    """Clip the actual crossing faces at a plate's cut edge in world metres."""
    x0,z0,x1,z1=bounds
    faces=vertices.reshape(-1,3,9)
    x,z=faces[:,:,0],faces[:,:,2]
    intersects=(x.max(axis=1)>=x0)&(x.min(axis=1)<=x1)&(z.max(axis=1)>=z0)&(z.min(axis=1)<=z1)
    interior=((x>=x0)&(x<=x1)&(z>=z0)&(z<=z1)).all(axis=1)
    parts=[faces[interior]]
    for triangle in faces[intersects&~interior]:
        polygon=clip_polygon(triangle,bounds)
        if len(polygon)>=3:
            parts.append(np.array([(polygon[0],polygon[i],polygon[i+1]) for i in range(1,len(polygon)-1)]))
    return np.concatenate(parts).reshape(-1,9)


def surface_vertices(survey, origin, bounds=None, max_vertices=None, ground_mode="orbit"):
    pieces=[]
    total=0
    features=(settlement_mesh.features(survey,ground_mode=ground_mode),mineral_features(survey),prop_features(survey))
    for group in features:
        for _,translation,vertices in group:
            vertices[:,:3] += np.subtract(translation,origin)
            if bounds:
                vertices=_clip_footprint(vertices,bounds)
            if len(vertices):
                total+=len(vertices)
                if max_vertices is not None and total>max_vertices:
                    raise ValueError("Surface geometry exceeds the interactive vertex budget")
                pieces.append(vertices)
    return np.concatenate(pieces) if pieces else np.empty((0,9),"<f4")


def browser_mesh(survey):
    """Build the same ground-registered geometry as the plate and DCC selection."""
    try:
        width,height,pitch=survey["width"],survey["height"],survey["pitch"]
        ox,oz=survey["origin"]
        data=survey.get("settlements") or {}
        routes,structures=data.get("routes",()),data.get("structures",())
        triangles=(survey.get("minerals") or {}).get("triangles",())
        props=survey.get("props") or ()
        if (len(structures)>4096 or len(triangles)>100000 or len(routes)>4096 or len(props)>4096
                or sum(len(record["points"]) for record in routes)>32768):
            raise ValueError("Surface geometry request exceeds the interactive feature budget")
        center=(ox+width*pitch/2,0,oz+height*pitch/2)
        return surface_vertices(survey,center,max_vertices=2_000_000)
    except (AttributeError,KeyError,IndexError,TypeError,OverflowError) as exc:
        raise ValueError("Invalid native surface features") from exc


def _surface_height(terrain,pitch,x,z):
    rows,cols=terrain.shape
    u=np.clip(x/pitch+(cols-1)/2,0,cols-1)
    v=np.clip(z/pitch+(rows-1)/2,0,rows-1)
    i,j=u.astype(int),v.astype(int)
    east,south=np.minimum(i+1,cols-1),np.minimum(j+1,rows-1)
    a,b=u-i,v-j
    return (1-b)*((1-a)*terrain[j,i]+a*terrain[j,east])+b*((1-a)*terrain[south,i]+a*terrain[south,east])


def cast_shadows(screen, depths, vertices, ground, ca, sa, scale, mid_y, projection):
    """Project the silhouettes onto the measured land and water surface."""
    points=vertices[:,:3]
    elevation=ground(points[:,0],points[:,2])
    raised=(points[:,1]-elevation).reshape(-1,3).max(axis=1)>.38
    if not raised.any():
        return
    shadow=vertices.reshape(-1,3,9)[raised].reshape(-1,9)
    x,y,z=shadow[:,0].copy(),shadow[:,1].copy(),shadow[:,2].copy()
    for _ in range(4):
        height=np.maximum(0,y-ground(shadow[:,0],shadow[:,2]))
        shadow[:,0],shadow[:,2]=x+.8*height,z+.56*height
    shadow[:,1]=ground(shadow[:,0],shadow[:,2])
    shade=np.zeros(depths.shape,dtype=bool)
    paint_triangles(screen,depths,shadow,ca,sa,scale,mid_y,projection,shadow_mask=shade)
    if shade.any():
        screen[shade]=(screen[shade]*[.76,.78,.81]).astype(np.uint8)


def paint_triangles(screen, depths, vertices, ca, sa, scale, mid_y, projection, shadow_mask=None, ground=None):
    """Depth-test each covered pixel against the same ray as the measured terrain."""
    h,w=depths.shape
    points=vertices[:,:3].reshape(-1,3,3)
    d=sa*points[:,:,0]+ca*points[:,:,2]
    x=w/2+scale*(ca*points[:,:,0]-sa*points[:,:,2])
    y=mid_y+scale*(.52*d-projection*points[:,:,1])
    x0=np.maximum(0,np.ceil(x.min(axis=1)-.5)).astype(int)
    y0=np.maximum(0,np.ceil(y.min(axis=1)-.5)).astype(int)
    nx=np.maximum(0,np.minimum(w-1,np.floor(x.max(axis=1)-.5)).astype(int)-x0+1)
    ny=np.maximum(0,np.minimum(h-1,np.floor(y.max(axis=1)-.5)).astype(int)-y0+1)
    dx1,dx2=x[:,1]-x[:,0],x[:,2]-x[:,0]
    dy1,dy2=y[:,1]-y[:,0],y[:,2]-y[:,0]
    det=dx1*dy2-dx2*dy1
    end=np.cumsum(np.where(np.abs(det)>1e-8,nx*ny,0))
    start=np.r_[0,end[:-1]]
    light=np.clip(vertices[::3,3:6] @ np.array([-.45,.77,-.45]),0,1)
    colors=np.clip(255*vertices[::3,6:]*(.76+.47*light[:,None]),0,255).astype(np.uint8)
    zbuffer=depths.reshape(-1)
    pixels=screen.reshape(-1,3)
    for offset in range(0,int(end[-1]),131072):
        sample=np.arange(offset,min(offset+131072,end[-1]))
        face=np.searchsorted(end,sample,side="right")
        k=sample-start[face]
        ix,iy=x0[face]+k%nx[face],y0[face]+k//nx[face]
        rx,ry=ix+.5-x[face,0],iy+.5-y[face,0]
        a=(rx*dy2[face]-ry*dx2[face])/det[face]
        b=(dx1[face]*ry-dy1[face]*rx)/det[face]
        inside=(a>=0)&(b>=0)&(a+b<=1)
        face,a,b=face[inside],a[inside],b[inside]
        index=iy[inside]*w+ix[inside]
        if ground is not None:
            p=points[face]
            xyz=p[:,0]+a[:,None]*(p[:,1]-p[:,0])+b[:,None]*(p[:,2]-p[:,0])
            above=xyz[:,1]+.025>=ground(xyz[:,0],xyz[:,2])
            face,a,b,index=face[above],a[above],b[above],index[above]
        # Terrain depth is quantized by the plate march; a fraction of a screen
        # pixel resolves coincident ground surfaces such as paths and crop rows.
        depth=(d[face,0]+a*(d[face,1]-d[face,0])+b*(d[face,2]-d[face,0])+.45/scale).astype(np.float32)
        if shadow_mask is not None:
            front=(depth>=zbuffer[index]-.65/scale)&np.isfinite(zbuffer[index])
            shadow_mask.reshape(-1)[index[front]]=True
            continue
        np.maximum.at(zbuffer,index,depth)
        front=depth>=zbuffer[index]
        pixels[index[front]]=colors[face[front]]
