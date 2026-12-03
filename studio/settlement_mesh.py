"""World-metre architecture from native settlement lifecycles and the surveyed terrain."""
import base64
import math
import zlib

import numpy as np

from .contact_mesh import clip_plane, clip_polygon, contact_records
from .survey import _graded_land


STONE = (.57, .54, .46)
LIME = (.84, .77, .61)
TIMBER = (.29, .20, .14)
OAK = (.53, .39, .25)
SHADE = (.18, .16, .14)
THATCH = (.65, .49, .28)
TILE = (.60, .30, .20)
SLATE = (.36, .39, .41)


def _number(value):
    if not isinstance(value, (float, int)) or not math.isfinite(value) or abs(value) > 1e10:
        raise ValueError("Invalid settlement coordinate")
    return float(value)


class Ground:
    def __init__(self, survey, mode="native"):
        self.ox, self.oz = map(_number, survey["origin"])
        self.pitch = _number(survey["pitch"])
        w, h = survey["width"], survey["height"]
        if type(w) is not int or type(h) is not int or not (1 <= w <= 1025 and 1 <= h <= 1025 and self.pitch > 0):
            raise ValueError("Invalid settlement ground grid")
        raw = base64.b64decode(survey["elevation"], validate=True)
        self.y = np.frombuffer(raw, "<f4").reshape(h, w)
        if not np.isfinite(self.y).all():
            raise ValueError("Non-finite ground elevation")
        self.w, self.h = w, h
        self.mode=mode
        self.details={}
        if survey.get("terrain_detail"):
            raw=base64.b64decode(survey["terrain_detail"],validate=True)
            for cell,x0,z0,x1,z1,roof,_ in contact_records(w,h,self.pitch,np.frombuffer(raw,"<f4")):
                self.details.setdefault(cell,[]).append((x0,z0,x1,z1,roof))

        self.columns = mode == "native" or (mode == "orbit" and (bool(self.details) or _graded_land(survey)))

    def native(self,x,z):
        col,row=(x-self.ox)/self.pitch,(z-self.oz)/self.pitch
        i=min(max(math.floor(col),0),self.w-1)
        j=min(max(math.floor(row),0),self.h-1)
        dx,dz=(col-i)*self.pitch,(row-j)*self.pitch
        for x0,z0,x1,z1,roof in reversed(self.details.get(j*self.w+i,())):
            if x0<=dx<x1 and z0<=dz<z1:
                return roof
        return float(self.y[j,i])

    def __call__(self, x, z):
        if self.columns:
            return self.native(x,z)
        col,row=(x-self.ox)/self.pitch,(z-self.oz)/self.pitch
        u = min(max(col - .5, 0), self.w-1)
        v = min(max(row - .5, 0), self.h-1)
        i, j = int(u), int(v)
        a, b = u-i, v-j
        east, south = min(i+1, self.w-1), min(j+1, self.h-1)
        if self.mode=="orbit":
            # The interactive terrain mesh splits each quad on its NE/SW diagonal.
            if a+b<=1:
                return float((1-a-b)*self.y[j,i]+a*self.y[j,east]+b*self.y[south,i])
            return float((a+b-1)*self.y[south,east]+(1-a)*self.y[south,i]+(1-b)*self.y[j,east])
        return float((1-b)*((1-a)*self.y[j,i]+a*self.y[j,east]) + b*((1-a)*self.y[south,i]+a*self.y[south,east]))

    def drape_patch(self,mesh,color,corners,origin,rotation=None):
        """Split a clearance polygon on native roofs, returning faces in its own local frame."""
        p=np.asarray(corners,dtype=float)
        if rotation:
            cosine,sine=rotation
            x,z=p[:,0].copy(),p[:,2].copy()
            p[:,0],p[:,2]=cosine*x-sine*z,sine*x+cosine*z
        for poly,roof in self.roof_polygons(p,origin):
            if rotation:
                face=[(cosine*x+sine*z,roof+lift,-sine*x+cosine*z) for x,lift,z in poly]
            else:
                face=[(x,roof+lift,z) for x,lift,z in poly]
            for k in range(1,len(face)-1):
                mesh.face(color,face[0],face[k],face[k+1])

    def roof_polygons(self,p,origin):
        """Yield each fragment and the native ground height in this local frame."""
        ox,oy,oz=origin
        west,south=(self.ox-ox)/self.pitch,(self.oz-oz)/self.pitch
        cols=np.floor(p[:,0]/self.pitch-west).astype(int)
        rows=np.floor(p[:,2]/self.pitch-south).astype(int)
        xmin,xmax=p[:,0].min(),p[:,0].max()
        zmin,zmax=p[:,2].min(),p[:,2].max()
        for row in range(max(0,rows.min()),min(rows.max()+1,self.h)):
            for col in range(max(0,cols.min()),min(cols.max()+1,self.w)):
                x0,z0=(col+west)*self.pitch,(row+south)*self.pitch
                left,right=max(0,xmin-x0),min(self.pitch,xmax-x0)
                near,far=max(0,zmin-z0),min(self.pitch,zmax-z0)
                if left>=right or near>=far:
                    continue
                floor=float(self.y[row,col])
                rects=[r for r in self.details.get(row*self.w+col,())
                       if r[2]>left and r[0]<right and r[3]>near and r[1]<far]
                zs=sorted({near,far,*(e for r in rects for e in (r[1],r[3]) if near<e<far)})
                for c,d in zip(zs,zs[1:]):
                    # A distant strip's refinement must not subdivide a whole row.
                    active=[r for r in rects if r[1]<d and r[3]>c]
                    xs=sorted({left,right,*(e for r in active for e in (r[0],r[2]) if left<e<right)})
                    for a,b in zip(xs,xs[1:]):
                        poly=clip_polygon(p,(x0+a,z0+c,x0+b,z0+d))
                        if len(poly)<3:
                            continue
                        roof=next((r[4] for r in reversed(active) if r[0]<b and r[2]>a),floor)-oy
                        yield poly,roof


class Mesh:
    """Local faces, assembled in batches to keep normal and colour conversion cheap."""
    def __init__(self):
        self.faces = []
        self.colors = []

    def face(self, color, a, b, c, d=None):
        self.faces.append((a, b, c))
        self.colors.append(color)
        if d is not None:
            self.faces.append((a, c, d))
            self.colors.append(color)

    def box(self, color, x0, y0, z0, x1, y1, z1):
        a,b,c,d = (x0,y0,z0),(x1,y0,z0),(x1,y0,z1),(x0,y0,z1)
        e,f,g,h = (x0,y1,z0),(x1,y1,z0),(x1,y1,z1),(x0,y1,z1)
        for side in ((a,b,c,d),(e,h,g,f),(a,e,f,b),(b,f,g,c),(c,g,h,d),(d,h,e,a)):
            self.face(color, *side)

    def beam(self, color, a, b, thickness):
        # A square rail/post/rafter along any axis; preserve a vertical side for rails.
        dx,dy,dz = (b[i]-a[i] for i in range(3))
        span = math.hypot(dx,dz)
        length = math.hypot(span,dy)
        if length < 1e-6:
            return
        r = thickness/2
        ux, uz = (dz/span,-dx/span) if span else (1.,0.)
        u = (r*ux,0,r*uz)
        v = (r*uz*dy/length,r*(ux*dz-uz*dx)/length,-r*ux*dy/length)
        def corners(point):
            return [tuple(point[k]+su*u[k]+sv*v[k] for k in range(3))
                    for su,sv in ((-1,-1),(1,-1),(1,1),(-1,1))]
        lo, hi = corners(a), corners(b)
        self.face(color,*lo[::-1])
        self.face(color,*hi)
        for i in range(4):
            j = (i+1)%4
            self.face(color,lo[i],lo[j],hi[j],hi[i])

    def vertices(self, angle=0):
        if not self.faces:
            return np.empty((0,9), "<f4")
        xyz = np.asarray(self.faces, np.float64)
        if angle:
            c, s = math.cos(angle), math.sin(angle)
            x, z = xyz[:,:,0].copy(), xyz[:,:,2].copy()
            xyz[:,:,0], xyz[:,:,2] = c*x-s*z, s*x+c*z
        normals = np.cross(xyz[:,1]-xyz[:,0], xyz[:,2]-xyz[:,0])
        lengths = np.linalg.norm(normals, axis=1)
        good = lengths > 1e-10
        vertices = np.empty((int(good.sum()),3,9), "<f4")
        vertices[:,:,:3] = xyz[good]
        vertices[:,:,3:6] = (normals[good]/lengths[good,None])[:,None,:]
        vertices[:,:,6:] = np.asarray(self.colors)[good,None,:]
        return vertices.reshape(-1,9)


def _keep(seed, member, damage):
    # Collapse the same members as damage increases across successive surveys.
    return damage <= 0 or ((zlib.crc32(str(member).encode(), seed) + .5)/2**32) > damage


def _footing(mesh, ground, w, l, top):
    corners = [(-w,-l),(-w,l),(w,l),(w,-l)]
    upper = [(x,top,z) for x,z in corners]
    lower = [(x,min(top-.25,ground(x,z)-.35),z) for x,z in corners]
    mesh.face(STONE,*upper)
    for i in range(4):
        j=(i+1)%4
        mesh.face(STONE,upper[j],upper[i],lower[i],lower[j])


def _house(mesh, kind, w, l, h, stage, damage, seed, ground):
    if kind=="mill":
        w*=.80  # Reserve a wheel race along the downslope wall within the lot.
    plinth = min(.55,h*.09)
    _footing(mesh, ground, w, l, plinth)
    if stage == 0:
        return
    wall = h*(.73 if kind=="townhouse" else .63 if kind in ("storehouse","workshop") else .52)
    storeys = (3 if h>=11 else 2) if kind=="townhouse" else 1
    beam = min(w*.10,.27)
    bays = max(2,min(5,round(2*l/3.8)))
    roof = SLATE if kind in ("mill","storehouse") else TILE if kind in ("market","workshop") or seed%4==0 else THATCH
    plaster = tuple(k*(.92+.08*(seed%7)/6) for k in LIME)
    eave = w*1.10
    roof_edge = wall-(h-wall)*.10
    zs = np.linspace(-l,l,bays+1)
    for i,z in enumerate(zs):
        if _keep(seed, ("frame",i), damage*.78):
            for sign in (-1,1):
                mesh.beam(TIMBER,(sign*w,plinth,z),(sign*w,wall,z),beam)
                inset=beam*.64 if stage==2 else 0
                mesh.beam(OAK,(sign*eave,roof_edge-inset,z),(0,h-inset,z),beam*.8)
    for i,(a,b) in enumerate(zip(zs,zs[1:])):
        for sign in (-1,1):
            if not _keep(seed, (i,sign), damage):
                continue
            x=sign*w
            mesh.beam(TIMBER,(x,wall,a),(x,wall,b),beam)
            for floor in range(1,storeys):
                sill=plinth+(wall-plinth)*floor/storeys
                mesh.beam(OAK,(x,sill,a),(x,sill,b),beam*1.17)
            if stage==1 or (kind=="market" and i%2==0) or (kind=="fishery" and i==0):
                mesh.beam(OAK,(x,wall-.95,a),(x,wall,min(b,a+.86)),beam*.65)
            else:
                # Inset plaster leaves the frame proud on both long elevations.
                inside=x-sign*beam*.48
                aa,bb=(a,b) if sign<0 else (b,a)
                mesh.face(plaster,(inside,plinth,aa),(inside,plinth,bb),(inside,wall,bb),(inside,wall,aa))
                mid=(a+b)*.5
                win=min((b-a)*.22,.58)
                wx=x+sign*.012
                floor_height=(wall-plinth)/storeys
                for floor in range(storeys):
                    sill=plinth+(floor+.35)*floor_height
                    lintel=plinth+(floor+.78)*floor_height
                    mesh.face(SHADE,(wx,sill,mid-win),(wx,sill,mid+win),(wx,lintel,mid+win),(wx,lintel,mid-win))
                    mesh.beam(OAK,(wx,sill,mid),(wx,lintel,mid),beam*.32)
                    if storeys>1:
                        mesh.beam(OAK,(wx,sill,mid-win),(wx,sill,mid+win),beam*.48)
                if i==0 or i==bays-1:
                    toe=a+beam if i==0 else b-beam
                    mesh.beam(TIMBER,(x,plinth,toe),(x,wall*.46,toe+(mid-toe)*.88),beam*.62)
            if stage==2 and _keep(seed,("roof",i,sign),min(1,damage*1.65)):
                za=a-(.25 if i==0 else 0)
                zb=b+(.25 if i==bays-1 else 0)
                if sign<0:
                    za,zb=zb,za
                courses=3 if roof==THATCH else 6
                for course in range(courses):
                    u=course/courses
                    v=(course+1)/courses
                    # Individual runs of slate, pantile or thatch share the ridge,
                    # with the lower edges sitting slightly proud of the next row.
                    ya=h+u*(roof_edge-h)
                    yb=h+v*(roof_edge-h)+min(.055,beam*.2)
                    tint=tuple(c*(.94+.08*((seed+course*5+i)%7)/6) for c in roof)
                    mesh.face(tint,(sign*eave*u,ya,za),(sign*eave*u,ya,zb),
                              (sign*eave*v,yb,zb),(sign*eave*v,yb,za))
                    edge=h+v*(roof_edge-h)
                    mesh.face(tuple(c*.84 for c in tint),
                              (sign*eave*v,yb,za),(sign*eave*v,yb,zb),
                              (sign*eave*v,edge,zb),(sign*eave*v,edge,za))
                mesh.beam(roof,(0,h,za),(0,h,zb),min(.18,beam*.65))
    for k,sign in enumerate((-1,1)):
        if stage==2 and _keep(seed,("gable",k),damage):
            z=sign*l
            a,b=(-w,w) if sign>0 else (w,-w)
            mesh.face(plaster,(a,plinth,z),(b,plinth,z),(b,wall,z),(a,wall,z))
            mesh.face(plaster,(a,wall,z),(b,wall,z),(0,h,z))
            mesh.beam(TIMBER,(a,wall,z),(b,wall,z),beam)
            mesh.beam(TIMBER,(0,wall,z),(0,h,z),beam*.75)
            door = min(w*.34,1.28) if kind=="storehouse" else min(w*.21,.76)
            dz=z+sign*.04
            mesh.face(SHADE,(-door,plinth,dz),(door,plinth,dz),(door,min(wall,2.4),dz),(-door,min(wall,2.4),dz))
            for side in (-1,1):
                mesh.beam(OAK,(side*door,plinth,dz),(side*door,min(wall,2.4),dz),beam*.52)
                mesh.beam(TIMBER,(side*w*.84,wall,z),(side*w*.3,wall+.45*(h-wall),z),beam*.56)
            if kind=="storehouse":
                # Shutter and projecting hoist for the granary loft.
                mesh.box(OAK,-w*.16,wall,z-.09,w*.16,wall+(h-wall)*.45,z+.09)
                mesh.beam(TIMBER,(0,wall+(h-wall)*.54,z),(0,wall+(h-wall)*.54,z+sign*.82),beam)
    if stage==2 and kind in ("cottage","workshop","farm","mill") and _keep(seed,"chimney",damage):
        endx=w*.32+min(.76,w*.2)
        endz=-l*.5+min(.81,l*.2)
        mesh.box(STONE,w*.32,wall,-l*.5,endx,h*.97,endz)
        mesh.box(STONE,w*.32-.06,h*.94,-l*.5-.06,endx+.06,h,endz+.06)
    if kind=="mill" and stage==2 and _keep(seed,"wheel",damage):
        flank=1 if ground(w,0)<ground(-w,0) else -1
        x=flank*(w+min(.40,w*.15))
        radius=min(l*.42,wall*.40)
        axle=radius+.24
        tips=[(x,axle+radius*math.cos(i*math.tau/12),radius*math.sin(i*math.tau/12)) for i in range(12)]
        for i,tip in enumerate(tips):
            mesh.beam(TIMBER,tip,tips[(i+1)%12],.19)
            if i%2==0:
                mesh.beam(OAK,(x,axle,0),tip,.15)
            mesh.beam(OAK,tip,(x+flank*.40,tip[1],tip[2]),.18)


def _tower(mesh,w,l,h,stage,damage,seed,ground):
    _footing(mesh,ground,w,l,.5)
    if stage==0:
        return
    height=h*(.55 if stage==1 else .9)
    thick=min(w,l)*.23
    for i,(x0,z0,x1,z1) in enumerate(((-w,-l,w,-l+thick),(-w,l-thick,w,l),
                                      (-w,-l+thick,-w+thick,l-thick),(w-thick,-l+thick,w,l-thick))):
        top=height*(1-damage*(.35+.52*((seed+i*3)%11)/10))
        mesh.box(STONE,x0,.45,z0,x1,top,z1)
        if stage==2:
            for j in range(3):
                if _keep(seed,(i,j),damage):
                    a,b=j/3,(j+.51)/3
                    xx=(x0+a*(x1-x0),x0+b*(x1-x0)) if i<2 else (x0,x1)
                    zz=(z0,z1) if i<2 else (z0+a*(z1-z0),z0+b*(z1-z0))
                    mesh.box(STONE,xx[0],top,zz[0],xx[1],top+h*.1,zz[1])
    if stage==2 and damage<.7:
        mesh.box(OAK,-w*.96,height*.78,-l*.96,w*.96,height*.8,l*.96)
        for z,sign in ((-l,-1),(l,1)):
            mesh.box(SHADE,-w*.07,height*.46,z-.025,w*.07,height*.65,z+.025)


def _wall(mesh,w,l,h,damage,seed,ground):
    _footing(mesh,ground,w,l,.4)
    crest=h*(1-.5*damage)
    mesh.box(STONE,-w,.35,-l,w,crest,l)
    merlons=max(2,min(10,round(l/2.2)))
    for i in range(merlons):
        if _keep(seed,("merlon",i),damage):
            a=-l+2*l*(i+.15)/merlons
            b=-l+2*l*(i+.65)/merlons
            mesh.box(STONE,-w,crest,a,w,crest+min(0.95,h*.24),b)


def _waterfront(mesh,kind,w,l,h,stage,damage,seed,ground):
    rows=max(2,min(9,math.ceil(l/2.5)+1))
    for i,z in enumerate(np.linspace(-l*.92,l*.92,rows)):
        for sign in (-1,1):
            x=w*.87*sign
            if _keep(seed,("pile",i,sign),damage*.6):
                r=min(.24,w*.08)
                mesh.box(TIMBER,x-r,min(-.3,ground(x,z)-.45),z-r,x+r,h+.17,z+r)
        if stage>0:
            mesh.beam(OAK,(-w,0,z),(w,0,z),min(h*.75,.45))
    if stage==0:
        return
    count=max(3,min(48,math.ceil(2*l/.65)))
    for i in range(count):
        if (stage==1 and i>=count//2) or not _keep(seed,("plank",i),damage):
            continue
        a=-l+i*2*l/count
        plank=tuple(k*(.9+.1*((seed+i*7)%11)/10) for k in OAK)
        mesh.box(plank,-w,.01,a,w,h,a+2*l/count-.018)
    if stage==2:
        for x in (-w*.84,w*.84):
            for z in ((-l*.72,0.,l*.72) if kind=="pier" and l>7 else (-l*.72,l*.72)):
                if _keep(seed,(x,z),damage):
                    mesh.box(TIMBER,x-.21,h,z-.21,x+.21,h+.75,z+.21)
                    mesh.box(OAK,x-.28,h+.57,z-.26,x+.28,h+.76,z+.26)
        if kind=="pier" and _keep(seed,"ladder",damage):
            # Paired tide ladders make either side of the seaward end accessible.
            z=-l*.84
            for side in (-1,1):
                x=side*(w+.07)
                bottom=min(h-.62,max(h-5.8,ground(x,z)+.28))
                for rail_z in (z-.31,z+.31):
                    mesh.beam(TIMBER,(x,bottom,rail_z),(x,h+.55,rail_z),.11)
                for y in np.arange(h-.18,bottom,-.33):
                    mesh.beam(OAK,(x,y,z-.32),(x,y,z+.32),.085)


def _field(mesh,w,l,h,stage,damage,seed,ground,planting=None,patch=None):
    planting = planting or {}
    vines = planting.get("kind")=="vine"
    health = planting.get("health",[1.]*5)
    if len(health)!=5 or not all(math.isfinite(v) and 0<=v<=1 for v in health):
        raise ValueError("Field health needs five fractions from zero to one")
    furrows=max(3,min(20,round(2*w/3.2 if vines else w*1.15)))
    # A native polygon clips against every roof it touches. Smooth displays
    # instead sample a long row at intervals to follow their continuous surface.
    slices=1 if patch else max(2,min(12,math.ceil(l/2)))
    if patch is None:
        def patch(pigment,corners):
            mesh.face(pigment,*[(x,ground(x,z)+lift,z) for x,lift,z in corners])
    for i in range(furrows):
        x=-w+i*2*w/furrows
        end=x+2*w/furrows
        vigour=health[min(4,int((i+.5)*5/furrows))]
        crop=stage>0 and vigour>.08 and _keep(seed,("crop",i),damage)
        color=(.62,.55,.26) if stage==2 and crop else (.40,.49,.25) if crop else (.49,.38,.26)
        if vines and crop:
            color=(.23,.41,.19)
        color=tuple(c*vigour+soil*(1-vigour) for c,soil in zip(color,(.31,.27,.19)))
        color=tuple(c*(.93+.09*((i+seed)%7)/6) for c in color)
        if vines and stage:
            mid=(x+end)/2
            posts=max(2,math.ceil(l/3.3))
            for k in range(posts+1):
                z=-l+2*l*k/posts
                y=ground(mid,z)
                mesh.box(TIMBER,mid-.08,y,z-.08,mid+.08,y+h,z+.08)
        for j in range(slices):
            a,b=-l+2*l*j/slices,-l+2*l*(j+1)/slices
            mid=x+(end-x)*.50
            ridge = h*(.95 if stage==2 else .40)*vigour if crop else min(.10,h*.24)
            stubble=x+.16*(end-x)
            if vines:
                # Bare ground between trellises makes the spacing of the vine rows visible.
                stubble=mid-.27
                patch((.47,.38,.25),((mid+.27,.04,a),(mid+.27,.04,b),(end,.04,b),(end,.04,a)))
                row_end=mid+.27
            else:
                row_end=end
            for lo,hi,yl,yh,pigment in ((x,stubble,.035,.045,(.47,.38,.25)),
                                       (stubble,mid,.045,ridge,color),(mid,row_end,ridge,.035,color)):
                patch(pigment,((lo,yl,a),(lo,yl,b),(hi,yh,b),(hi,yh,a)))


def _boat(mesh, kind, half_beam, half_length, height, stage, damage, seed):
    """Clinker-built hull lofted around its surveyed floating waterline."""
    cargo = kind == "cargo_boat"
    draft = half_beam * (1.15/2.1 if cargo else .65/1.4)
    freeboard = min(half_beam * (.56 if cargo else .42), height * .26)
    stations = (-1., -.83, -.56, -.27, 0., .30, .60, .85, 1.)
    # Each station runs from the keel, through the turn of the bilge, to the sheer.
    breadths = (.028, .52, .87, .98, 1., .98, .87, .62, .28 if cargo else .055)

    def frame(index, side):
        length = stations[index]
        beam = half_beam * breadths[index]
        sheer = freeboard * (1 + .68 * abs(length) ** 2.4)
        keel = -draft * (1 - .90 * abs(length) ** 2.8)
        z = half_length * length
        return [(0., keel, z), (side * beam * .54, keel * .66, z),
                (side * beam * .90, .035 + sheer * .04, z), (side * beam, sheer, z)]

    rail = max(.055, min(.18, half_beam * .095))
    for station in range(len(stations)):
        for side in (-1, 1):
            section = frame(station, side)
            for a,b in zip(section, section[1:]):
                mesh.beam(TIMBER, a, b, rail * .78)
            if station == len(stations)-1:
                continue
            next_section = frame(station+1, side)
            if side == 1:
                mesh.beam(TIMBER, section[0], next_section[0], rail)
            if stage == 0:
                continue
            if side == 1:
                # The removable floorboards sit above the waterline on the ribs,
                # spanning the bilge beneath the thwarts.
                for j in range(5):
                    u,v=-1.+.4*j,-1.+.4*(j+1)
                    panel=tuple(c*(.88+.09*(j%3)/2) for c in OAK)
                    def sole(frame_point,ratio):
                        x,y,z=frame_point
                        return (.92*x*ratio,.18*y,z)
                    mesh.face(panel,sole(section[-1],u),sole(next_section[-1],u),
                              sole(next_section[-1],v),sole(section[-1],v))
            for plank in range(3):
                if plank > 0 and not _keep(seed, ("strake", station, side, plank), damage * .82):
                    continue
                color = ((.32,.23,.17), (.49,.32,.20), (.58,.40,.25))[plank]
                a,b,c,d = section[plank], section[plank+1], next_section[plank+1], next_section[plank]
                mesh.face(color, *( (a,b,c,d) if side > 0 else (d,c,b,a) ))
            if _keep(seed, ("sheer",station,side), damage * .72):
                mesh.beam(TIMBER, section[-1], next_section[-1], rail)
    for station in (0, len(stations)-1):
        left,right = frame(station,-1),frame(station,1)
        mesh.beam(OAK,left[0],left[-1],rail)
        if stage:
            for plank in range(3):
                mesh.face(OAK,left[plank],right[plank],right[plank+1],left[plank+1])
    if stage == 0:
        return
    for station in (2,4,6):
        left,right=frame(station,-1)[-1],frame(station,1)[-1]
        y=min(left[1],right[1])*.77
        mesh.box(OAK,left[0]*.97,y-rail,left[2]-rail,right[0]*.97,y,right[2]+rail)
    if stage < 2:
        return
    mast_z = -.17 * half_length
    intact = _keep(seed, "mast", min(1., damage * 1.45))
    top = height if intact else max(freeboard*1.35, height*.32)
    mast = (0.,top,mast_z)
    mesh.beam(OAK, (0.,-draft*.65,mast_z), mast, rail*1.38)
    if intact:
        # A fishing lug is slung diagonally; a merchant yard runs athwartships.
        tips = ((-.86*half_beam, top*.78, mast_z-.17*half_length),
                (.86*half_beam, top*.85, mast_z+.17*half_length)) if not cargo else (
                    (-.90*half_beam,top*.82,mast_z), (.90*half_beam,top*.82,mast_z))
        mesh.beam(TIMBER, tips[0], tips[1], rail)
        sail = (.76,.70,.53) if cargo else (.69,.56,.39)
        for i in range(6):
            def at(t):
                return tuple(a+(b-a)*t for a,b in zip(*tips))
            a,b=at((i+.04)/6),at((i+.96)/6)
            belly = rail * (1.3 + .35*math.sin(math.pi*(i+.5)/6))
            mesh.beam(sail,(a[0],a[1]-.65*belly,a[2]),(b[0],b[1]-.65*belly,b[2]),belly)
        for side in (-1,1):
            mesh.beam(TIMBER,mast,(side*half_beam,freeboard,half_length*.29),rail*.26)
        mesh.beam(TIMBER,mast,(0.,freeboard*1.5,-half_length*.92),rail*.26)
    if cargo and _keep(seed,"cargo",damage):
        for side in (-1,1):
            x=side*half_beam*.31
            mesh.box(OAK,x-half_beam*.21,freeboard*.35,half_length*.12,
                     x+half_beam*.21,freeboard*1.20,half_length*.5)
    elif not cargo and _keep(seed,"net",damage):
        # The net hangs over one gunwale from the stern thwart and trails inboard.
        for i in range(7):
            z=half_length*(.2+i*.057)
            beam=half_beam*(1-.18*i/6)
            mesh.beam((.41,.36,.25),(-beam*.60,freeboard*.76,z-.12),(-beam,freeboard*1.08,z),rail*.37)
            mesh.beam((.48,.41,.29),(-beam,freeboard*1.08,z),(-beam*.98,freeboard*.34,z+.16),rail*.34)


def _moor(mesh, vessel, pier):
    """Tie both ends to the near working face of the native assigned pier."""
    va,pa=(math.radians(s["bearing"]) for s in (vessel,pier))
    dx,dz=vessel["x"]-pier["x"],vessel["z"]-pier["z"]
    pier_side=1 if dx*math.cos(pa)+dz*math.sin(pa)>0 else -1
    vessel_side=-1 if dx*math.cos(va)+dz*math.sin(va)>0 else 1
    span,beam=vessel["length_m"]/2,vessel["width_m"]/2
    for end,along in ((-1,-.72),(1,0. if pier["length_m"]>14 else .72)):
        px=pier_side*pier["width_m"]*.42
        pz=along*pier["length_m"]*.5
        wx=math.cos(pa)*px-math.sin(pa)*pz-dx
        wz=math.sin(pa)*px+math.cos(pa)*pz-dz
        target=(math.cos(va)*wx+math.sin(va)*wz,
                pier["base_m"]+pier["height_m"]+.49-vessel["base_m"],
                -math.sin(va)*wx+math.cos(va)*wz)
        bow=(vessel_side*beam*.74,beam*.46,end*span*.69)
        mid=tuple((a+b)*.5 for a,b in zip(bow,target))
        slack=min(.42,math.dist(bow,target)*.04)
        mid=(mid[0],mid[1]-slack,mid[2])
        mesh.beam(TIMBER,bow,mid,.055)
        mesh.beam(TIMBER,mid,target,.055)


def _refuge(mesh,w,l,h,stage,damage,seed):
    """A low shored lean-to; its frame is measured from the actual cave floor."""
    beam=min(.16,.095*w)
    front,back=-l*.90,l*.90
    for side in (-1,1):
        x=side*w*.91
        mesh.beam(TIMBER,(x,beam,front),(x,beam,back),beam)
    if stage==0:
        return
    def roof(z):
        return h*(.90-.32*(z-front)/(back-front))
    for i,z in enumerate((front,0.,back)):
        if not _keep(seed,("bent",i),damage*.80):
            continue
        for side in (-1,1):
            x=side*w*.90
            mesh.beam(TIMBER,(x,beam,z),(x,roof(z),z),beam)
            mesh.beam(OAK,(x,roof(z)-h*.22,z),(x-side*w*.25,roof(z),z),beam*.62)
        mesh.beam(OAK,(-w*.93,roof(z),z),(w*.93,roof(z),z),beam)
    for side in (-1,1):
        x=side*w*.84
        mesh.beam(TIMBER,(x,roof(front),front),(x,roof(back),back),beam)
    if stage==1:
        return
    # Split-board canopy, a windbreak at the back, and the raised dry sleeping bench.
    for i in range(7):
        if _keep(seed,("board",i),damage):
            a,b=-w+i*2*w/7,-w+(i+.95)*2*w/7
            color=tuple(c*(.88+.12*((i+seed)%5)/4) for c in OAK)
            mesh.face(color,(a,roof(-l)+beam*.45,-l),(a,roof(l)+beam*.45,l),
                      (b,roof(l)+beam*.45,l),(b,roof(-l)+beam*.45,-l))
    for i in range(4):
        if _keep(seed,("windbreak",i),damage):
            y=h*(.12+i*.115)
            mesh.box(OAK,-w*.88,y,back-beam*.4,w*.88,y+h*.09,back+beam*.4)
    if _keep(seed,"bunk",damage):
        for z in (-l*.47,l*.48):
            for x in (-w*.83,-w*.12):
                mesh.box(TIMBER,x-beam*.45,0,z-beam*.45,x+beam*.45,h*.20,z+beam*.45)
        mesh.box(OAK,-w*.90,h*.17,-l*.66,-w*.04,h*.22,l*.70)
        mesh.box(THATCH,-w*.86,h*.22,-l*.57,-w*.09,h*.26,l*.64)
        mesh.beam((.59,.48,.34),(-w*.81,h*.30,l*.50),(-w*.13,h*.30,l*.50),beam*1.35)


def _structure(record, ground, pier=None):
    x,z,y=(_number(record[k]) for k in ("x","z","base_m"))
    w,l,h=(_number(record[k]) for k in ("width_m","length_m","height_m"))
    if min(w,l,h)<=0:
        raise ValueError("Settlement structures require positive dimensions")
    angle=math.radians(_number(record["bearing"]))
    c,s=math.cos(angle),math.sin(angle)
    def local_ground(lx,lz):
        return ground(x+c*lx-s*lz,z+s*lx+c*lz)-y
    kind,stage,damage,seed=_state(record)
    mesh=Mesh()
    if kind in ("fishing_boat","cargo_boat"):
        _boat(mesh,kind,w/2,l/2,h,stage,damage,seed)
        if pier and pier["stage"]==2 and pier["damage"]<.65:
            _moor(mesh,record,pier)
    elif kind in ("quay","pier"):
        _waterfront(mesh,kind,w/2,l/2,h,stage,damage,seed,local_ground)
    elif kind=="tower":
        _tower(mesh,w/2,l/2,h,stage,damage,seed,local_ground)
    elif kind=="wall":
        _wall(mesh,w/2,l/2,h,damage,seed,local_ground)
    elif kind=="field":
        patch=None
        if ground.columns:
            def patch(color,corners):
                ground.drape_patch(mesh,color,corners,(x,y,z),(c,s))
        _field(mesh,w/2,l/2,h,stage,damage,seed,local_ground,record.get("crop"),patch)
    elif kind=="refuge":
        _refuge(mesh,w/2,l/2,h,stage,damage,seed)
    else:
        _house(mesh,kind,w/2,l/2,h,stage,damage,seed,local_ground)
    return (x,y,z),mesh.vertices(angle)


def _state(record):
    stage=record["stage"]
    damage=_number(record["damage"])
    if type(stage) is not int or not 0<=stage<=2 or not 0<=damage<=1:
        raise ValueError("Invalid settlement lifecycle")
    seed=zlib.crc32(str(record["id"]).encode())
    return record["kind"],stage,damage,seed


def _outside_footprint(face,edges):
    """Subtract a convex older pavement polygon in plan, preserving local Y."""
    inside=face
    strips=[]
    for nx,nz,offset in edges:
        distances=[nx*p[0]+nz*p[2]-offset for p in inside]
        if max(distances)<=1e-8:
            return (face,)
        if min(distances)>=-1e-8:
            continue
        left,right=[],[]
        previous=inside[-1]
        d0=distances[-1]
        for current,d1 in zip(inside,distances):
            if (d0<0)!=(d1<0):
                cut=previous+(current-previous)*(d0/(d0-d1))
                left.append(cut)
                right.append(cut)
            (left if d1>=0 else right).append(current)
            previous,d0=current,d1
        if len(right)>=3:
            strips.append(right)
        inside=left
    return strips


class _Pavements:
    """Spatial index of built footprints. Older pavement owns a shared junction."""
    def __init__(self):
        self.buckets={}
        self.skins=[]
        self.origin=None

    def exposed(self,poly,origin,owner):
        if self.origin is None:
            self.origin=np.array(origin)
        offset=origin-self.origin
        face=np.asarray(poly)+offset
        xmin,ymin,zmin=face.min(axis=0)
        xmax,ymax,zmax=face.max(axis=0)
        # A purely vertical intersection has no road surface area.
        if xmax-xmin<1e-8 or zmax-zmin<1e-8:
            return ()
        keys=[(i,j) for i in range(math.floor(xmin/5),math.ceil(xmax/5))
                    for j in range(math.floor(zmin/5),math.ceil(zmax/5))]
        candidates=sorted({n for key in keys for n in self.buckets.get(key,())})
        pieces=[face]
        for n in candidates:
            old,x0,z0,x1,z1,edges=self.skins[n]
            if old==owner or xmax<=x0 or xmin>=x1 or zmax<=z0 or zmin>=z1:
                continue
            pieces=[part for piece in pieces for part in _outside_footprint(piece,edges)]
            if not pieces:
                return ()
        # Face winding is clockwise in plan. Unit normals point into the strip.
        edges=[]
        for a,b in zip(face,np.roll(face,-1,axis=0)):
            dx,dz=b[0]-a[0],b[2]-a[2]
            length=math.hypot(dx,dz)
            if length>1e-9:
                nx,nz=dz/length,-dx/length
                edges.append((nx,nz,nx*a[0]+nz*a[2]))
        if len(edges)>=3:
            index=len(self.skins)
            self.skins.append((owner,xmin,zmin,xmax,zmax,edges))
            for key in keys:
                self.buckets.setdefault(key,[]).append(index)
        return (np.asarray(piece)-offset for piece in pieces)


def _route(record,ground,pavements=None):
    kind,stage,damage,seed=_state(record)
    points=np.array([[ _number(v) for v in point ] for point in record["points"]],dtype=float)
    if points.ndim!=2 or points.shape[1]!=3 or len(points)<2:
        raise ValueError("A route needs two or more XYZ points")
    w=_number(record["width_m"])/2
    if not 0<w<=max(ground.w,ground.h)*ground.pitch:
        raise ValueError("Route width is outside the surveyed domain")
    origin=points[0].copy()
    points-=origin
    mesh=Mesh()
    bridge=kind=="bridge"
    cave_path=kind=="cave_path"
    # Older surveys sampled the terrain at the centreline. A graded road stores
    # the surveyed pavement elevation across its entire width, like a bridge deck.
    grading = record.get("grading")
    drape=not bridge and not cave_path and grading is None
    # Joined offsets keep road ribbons continuous around bends.
    displacement=np.diff(points[:,[0,2]],axis=0)
    points=points[np.r_[True,np.linalg.norm(displacement,axis=1)>1e-5]]
    if len(points)<2:
        return tuple(origin),mesh.vertices()
    if drape:
        # A road keeps its historical clearance from the present voxel column.
        # Apply that clearance to the surface this consumer actually displays.
        # Buried roads keep negative clearance after deposition or uplift.
        lifts=[y+origin[1]-ground.native(x+origin[0],z+origin[2]) for x,y,z in points]
    tangents=np.diff(points[:,[0,2]],axis=0)
    lengths=np.linalg.norm(tangents,axis=1)
    if kind=="road" and grading is not None and not grading["ready"]:
        reach=_number(grading.get("worked_length_m",0))
        if reach>0:
            stations=np.r_[0.,np.cumsum(lengths)]
            i=min(len(lengths)-1,stations[1:].searchsorted(reach))
            direction=tangents[i]/lengths[i]
            stop=points[i,[0,2]] + direction*min(lengths[i],reach-stations[i])
            normal=np.array([-direction[1],direction[0]])
            for x,z in (stop-normal*w,stop+normal*w):
                bed=ground(x+origin[0],z+origin[2])-origin[1]
                mesh.box(TIMBER,x-.07,bed,z-.07,x+.07,bed+.80,z+.07)
        return tuple(origin),mesh.vertices()
    stride=2.4 if bridge else max(2,ground.pitch*.45)
    steps=np.clip(np.ceil(lengths/stride),1,48).astype(int)
    if steps.sum()>16000:
        raise ValueError("Route exceeds the mesh segment budget")
    normals=np.column_stack((-tangents[:,1],tangents[:,0]))/lengths[:,None]
    sides=np.vstack((normals[0],normals[:-1]+normals[1:],normals[-1]))
    sides/=np.maximum(np.linalg.norm(sides,axis=1)[:,None],1e-9)
    sides[1:-1]/=np.maximum((sides[1:-1]*normals[1:]).sum(axis=1),.55)[:,None]
    for i,(a,b) in enumerate(zip(points,points[1:])):
        divisions=steps[i]
        # A graded column can differ from its centre sample by half its diagonal
        # times the grade. Include the 12 cm wearing course and 8 cm bed tolerance.
        support = .20 + abs(b[1]-a[1])/lengths[i] * min(ground.pitch,1.) * math.sqrt(.5)
        def cross(t):
            p=a+(b-a)*t
            sx,sz=(sides[i]*(1-t)+sides[i+1]*t)*w
            def at(sign):
                x,z=p[0]+sign*sx,p[2]+sign*sz
                y=p[1]
                if drape:
                    y=(1-t)*lifts[i]+t*lifts[i+1]
                    if not ground.columns:
                        y+=ground(origin[0]+x,origin[2]+z)-origin[1]
                return (x,y,z)
            return at(-1),at(1)
        for j in range(divisions):
            p,q=cross(j/divisions)
            r,s=cross((j+1)/divisions)
            if bridge:
                def lower(pt):
                    return (pt[0],pt[1]-.34,pt[2])
                active=_keep(seed,(i,j),damage)
                if j%3==0 or (i==len(points)-2 and j==divisions-1):
                    for v in ((p,q) if j%3==0 else (r,s)):
                        floor=ground(origin[0]+v[0],origin[2]+v[2])-origin[1]
                        mesh.beam(TIMBER,(v[0],min(floor-.35,v[1]-.65),v[2]),v,.34)
                if stage==0 or not active:
                    continue
                for start,end in ((p,r),(q,s)):
                    mesh.beam(TIMBER,lower(start),lower(end),.40)
                    if stage==2:
                        high=(start[0],start[1]+.94,start[2])
                        mesh.beam(TIMBER,start,high,.16)
                        mesh.beam(OAK,high,(end[0],end[1]+.94,end[2]),.16)
                if stage==1 and j%2:
                    continue
                color=tuple(k*(.88+.12*((i+j)%3)/2) for k in OAK)
            elif cave_path:
                color=(.52,.46,.34)
            else:
                color=(.62,.52,.39) if stage==2 else (.52,.45,.34)
                if damage and not _keep(seed,(i,j),damage*.7):
                    color=(.48,.46,.32)
            if grading is not None and kind=="road":
                for poly,roof in ground.roof_polygons(np.asarray((p,q,s,r)),origin):
                    face=clip_plane(poly,1,roof+support,-1)
                    if len(face)>=3:
                        if damage:
                            x,_,z=np.mean(face,axis=0)+origin
                            remnant=.5+.27*math.sin(x*.77+z*.31)+.22*math.cos(z*.91-x*.18)
                            if remnant<=damage:
                                continue
                        pieces=pavements.exposed(face,origin,record["id"]) if pavements else (face,)
                        for piece in pieces:
                            for k in range(1,len(piece)-1):
                                mesh.face(color,piece[0],piece[k],piece[k+1])
            elif drape and ground.columns:
                ground.drape_patch(mesh,color,(p,q,s,r),origin)
            else:
                mesh.face(color,p,q,s,r)
    return tuple(origin),mesh.vertices()


def features(survey, check_cancel=lambda: None, *, ground_mode="native"):
    """Yield the authoritative record, world translation and local triangle vertices."""
    data=survey.get("settlements")
    if not data:
        return
    ground=Ground(survey,ground_mode)
    routes=data.get("routes",())
    paved=sum((r.get("grading") or {}).get("ready") is True for r in routes)
    pavements=_Pavements() if paved>1 else None
    for record in routes:
        check_cancel()
        origin,vertices=_route(record,ground,pavements)
        if len(vertices):
            yield record,origin,vertices
    structures=data.get("structures",())
    piers={r["id"]:r for r in structures if r["kind"]=="pier"}
    moorings={b["vessel_id"]:piers.get(b["pier_id"]) for b in data.get("berths",())}
    for record in structures:
        check_cancel()
        if record.get("grading", {}).get("ready") is False:
            continue
        origin,vertices=_structure(record,ground,moorings.get(record["id"]))
        if len(vertices):
            yield record,origin,vertices


