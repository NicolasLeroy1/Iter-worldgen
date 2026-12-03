"""Conforming terrain faces at local edit and material-brick boundaries."""
from array import array
from bisect import bisect_left, bisect_right
from functools import lru_cache
import math


def contact_records(width,height,pitch,data):
    offset=0
    while offset<len(data):
        if len(data)-offset<7:
            raise ValueError("Incomplete terrain detail header")
        cell,x0,z0,x1,z1,roof,count=map(float,data[offset:offset+7])
        if not (cell.is_integer() and 0<=cell<width*height and 0<=x0<x1<=pitch
                and 0<=z0<z1<=pitch and math.isfinite(roof) and count.is_integer()
                and 0<=count<=(len(data)-offset-7)//2):
            raise ValueError("Invalid terrain detail rectangle")
        offset+=7
        air=data[offset:offset+2*int(count)].reshape(-1,2).tolist()
        if any(not (a<b<=roof) for a,b in air):
            raise ValueError("Invalid terrain detail cavity")
        offset+=2*int(count)
        yield int(cell),x0,z0,x1,z1,roof,air


def clip_plane(vertices,axis,edge,sign):
    if not len(vertices):
        return []
    previous=vertices[-1]
    remaining=[]
    for current in vertices:
        a,b=(previous[axis]-edge)*sign,(current[axis]-edge)*sign
        if (a<0)!=(b<0):
            remaining.append(previous+(current-previous)*(a/(a-b)))
        if b>=0:
            remaining.append(current)
        previous=current
    return remaining


def clip_polygon(vertices,bounds):
    """Clip XYZ vertices and their linearly varying attributes to an XZ rectangle."""
    x0,z0,x1,z1=bounds
    for axis,edge,sign in ((0,x0,1),(0,x1,-1),(2,z0,1),(2,z1,-1)):
        vertices=clip_plane(vertices,axis,edge,sign)
    return vertices


def mesh(width, height, pitch, surface, caves, records, floor, limit, check_cancel):
    """Return indexed triangles in metres relative to the survey's X/Z corner."""
    patches = {}
    local = {}
    minimum = min(float(min(surface)), min((v[0][0] for v in caves.values()), default=math.inf))
    for cell, x0, z0, x1, z1, roof, gaps in records:
        row, col = divmod(cell, width)
        rect = (col*pitch+x0, row*pitch+z0, col*pitch+x1, row*pitch+z1)
        local.setdefault(cell, []).append((*rect, roof, gaps))
        minimum = min(minimum, roof, gaps[0][0] if gaps else math.inf)
    base = min(floor, minimum-pitch)

    def column(roof, gaps):
        bands, low = [], base
        for a,b in gaps:
            if low < a:
                bands.append((low,a))
            low = b
        if low < roof:
            bands.append((low,roof))
        return tuple(bands)

    base_x = [i*pitch for i in range(width+1)]
    base_z = [i*pitch for i in range(height+1)]
    for cell, rects in local.items():
        row, col = divmod(cell,width)
        xs = sorted({base_x[col],base_x[col+1], *(v for r in rects for v in (r[0],r[2]))})
        zs = sorted({base_z[row],base_z[row+1], *(v for r in rects for v in (r[1],r[3]))})
        nx, nz = len(xs)-1,len(zs)-1
        if nx*nz > limit:
            raise ValueError("Terrain mesh exceeds one million faces")
        bands = [column(surface[cell],caves.get(cell,()))]*(nx*nz)
        xi, zi = {x:i for i,x in enumerate(xs)}, {z:i for i,z in enumerate(zs)}
        for x0,z0,x1,z1,roof,gaps in rects:
            shape = column(roof,gaps)
            for z in range(zi[z0],zi[z1]):
                for x in range(xi[x0],xi[x1]):
                    bands[z*nx+x] = shape
        patches[cell] = (xs,zs,bands)

    def bin_at(axis, value, side):
        return (bisect_left if side < 0 else bisect_right)(axis,value)-1

    def parent(x,z,sx,sz):
        col, row = bin_at(base_x,x,sx), bin_at(base_z,z,sz)
        if 0 <= col < width and 0 <= row < height:
            return row*width+col
        return None

    @lru_cache(maxsize=3*(width+1))
    def regular(cell):
        return column(surface[cell],caves.get(cell,()))

    def at(x,z,sx,sz):
        cell = parent(x,z,sx,sz)
        if cell is None:
            return ()
        if cell not in patches:
            return regular(cell)
        xs,zs,bands = patches[cell]
        return bands[bin_at(zs,z,sz)*(len(xs)-1)+bin_at(xs,x,sx)]

    @lru_cache(maxsize=8*(width+1))
    def contacts(point):
        sides = [at(*point,sx,sz) for sx,sz in ((-1,-1),(1,-1),(1,1),(-1,1))]
        levels = sorted({y for bands in sides for band in bands for y in band})
        result = [(y,False) for y in levels]
        for lo,hi in zip(levels,levels[1:]):
            middle = (lo+hi)/2
            occupied = [any(a < middle < b for a,b in bands) for bands in sides]
            if occupied in ([1,0,1,0],[0,1,0,1]):
                result.append((middle,True))
        return sorted(result)

    vertices, triangles = array("f"),array("I")
    vertices.extend((width*pitch/2,base,height*pitch/2))
    ids = {}
    faces = 0

    def vertex(point,y,owner=None):
        key = (*point,y,owner)
        index = ids.get(key)
        if index is None:
            index = len(vertices)//3
            vertices.extend((point[0],y,point[1]))
            ids[key]=index
        return index

    def count():
        nonlocal faces
        faces+=1
        if faces > limit:
            raise ValueError("Terrain mesh exceeds one million faces")

    def horizontal(ring,y,up):
        count()
        ids = [vertex(p,y) for p in (ring if up else reversed(ring))]
        if len(ids)==4:
            triangles.extend((ids[0],ids[1],ids[2],ids[0],ids[2],ids[3]))
        else:
            centre = vertex(tuple((min(v)+max(v))/2 for v in zip(*ring)),y)
            for a,b in zip(ids,ids[1:]+ids[:1]):
                triangles.extend((centre,a,b))

    def wall(a,b,lo,hi,owner):
        count()
        left,start = vertex(a,lo),vertex(b,lo)
        for level,split in contacts(a):
            if lo<level<hi:
                v=vertex(a,level,owner if split else None)
                triangles.extend((left,v,start))
                left=v
        end=vertex(a,hi)
        triangles.extend((left,end,start))
        for level,split in contacts(b):
            if lo<level<hi:
                v=vertex(b,level,owner if split else None)
                triangles.extend((end,v,start))
                start=v
        triangles.extend((end,vertex(b,hi),start))

    def tile(owner, rect, bands):
        x0,z0,x1,z1 = rect
        ring = []
        # Viewed from above, these edges wind counterclockwise about +Y.
        for axis,edge,start,end,sign in ((0,x0,z0,z1,-1),(1,z1,x0,x1,1),
                (0,x1,z1,z0,1),(1,z0,x1,x0,-1)):
            sx,sz = (sign,0) if axis==0 else (0,sign)
            def point(t):
                return (edge,t) if axis==0 else (t,edge)
            other=parent(*point((start+end)/2),sx,sz)
            breaks=[]
            if other in patches:
                cross=patches[other][1-axis]
                low,high=sorted((start,end))
                breaks=cross[bisect_right(cross,low):bisect_left(cross,high)]
                if start>end:
                    breaks.reverse()
            ends=[start,*breaks,end]
            for a,b in zip(ends,ends[1:]):
                left,right=point(a),point(b)
                ring.append(left)
                adjacent=at(*point((a+b)/2),sx,sz)
                if other is None:
                    triangles.extend((0,vertex(right,base),vertex(left,base)))
                for lo,hi in bands:
                    for low,high in adjacent:
                        if low>=hi:
                            break
                        if lo<low:
                            wall(right,left,lo,low,owner)
                        lo=max(lo,high)
                    if lo<hi:
                        wall(right,left,lo,hi,owner)
        for lo,hi in bands:
            horizontal(ring,hi,True)
            if lo>base:
                horizontal(ring,lo,False)

    for cell in range(width*height):
        row,col=divmod(cell,width)
        if col==0:
            check_cancel()
        if cell not in patches:
            tile((cell,0),(base_x[col],base_z[row],base_x[col+1],base_z[row+1]),regular(cell))
            continue
        xs,zs,bands=patches[cell]
        for iz,(z0,z1) in enumerate(zip(zs,zs[1:])):
            for ix,(x0,x1) in enumerate(zip(xs,xs[1:])):
                k=iz*(len(xs)-1)+ix
                tile((cell,k),(x0,z0,x1,z1),bands[k])
    return vertices,triangles,base
