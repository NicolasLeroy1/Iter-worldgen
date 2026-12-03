"""Measurements along the surveyed road and a repeatable cut across its bed."""

from io import BytesIO

import numpy as np

from ..survey import _SurveyRoof


class _Alignment:
    """Interpolate the surveyed centreline by horizontal distance in metres."""
    def __init__(self,route):
        points=np.asarray(route["points"],dtype=float)
        delta=np.diff(points,axis=0)
        lengths=np.hypot(delta[:,0],delta[:,2])
        keep=lengths>1.e-6
        self.starts=points[:-1][keep]
        self.delta=delta[keep]
        self.lengths=lengths[keep]
        self.ends=self.lengths.cumsum()

    def at(self,stations):
        seg=np.minimum(np.searchsorted(self.ends,stations),len(self.ends)-1)
        directions=self.delta[seg]/self.lengths[seg,None]
        xyz=self.starts[seg]+directions*(stations-(self.ends-self.lengths)[seg])[:,None]
        return xyz,directions


def _roads(frame):
    return [r for r in frame.get("settlements",{}).get("routes",())
            if r["kind"]=="road" and r["id"].startswith("road/")]


def measure_road(frames):
    before, after = frames[0], frames[-1]
    original, built = _SurveyRoof(before), _SurveyRoof(after)
    routes = _roads(after)
    distance, steepest = 0., 0.
    crossfalls, lengths = [], []
    best_cut, transect = -1., None
    for route in routes:
        alignment = _Alignment(route)
        if not len(alignment.ends):
            continue
        ends = alignment.ends
        distance += ends[-1]
        steepest = max(steepest, float(np.max(np.abs(alignment.delta[:,1]) / alignment.lengths)))

        # Sample at equal distances in world metres, independent of route tessellation.
        n = max(1, int(np.ceil(ends[-1])))
        step = ends[-1] / n
        stations = (np.arange(n)+.5)*step
        xyz, directions = alignment.at(stations)
        x, z = xyz[:,0], xyz[:,2]
        w = route["width_m"]
        dx, dz = -directions[:,2]*w*.30, directions[:,0]*w*.30
        edges = [np.stack((roof(x+dx,z+dz),roof(x-dx,z-dz))) for roof in (original,built)]
        crossfalls.append(np.stack([np.abs(heights[0]-heights[1]) for heights in edges]))
        lengths.append(np.full(n, step))

        # The editor's sections run east-west. Prefer a transverse cut away
        # from junctions that shows both the uphill excavation and downhill fill.
        change = edges[1]-edges[0]
        fill = np.maximum(0,change.max(axis=0))
        cut = np.maximum(0,-change.min(axis=0))
        half = max(w*2.7, after["pitch"]*1.35)
        ground = original(x,z)
        west_rise, east_rise = ground-original(x-half,z), original(x+half,z)-ground
        # A monotone hillside illustrates the uphill and downhill shoulders
        # more clearly than a section along the bottom of the valley.
        one_slope = np.abs(west_rise+east_rise) / np.maximum(.01,np.abs(west_rise)+np.abs(east_rise))
        score = (cut + fill + np.minimum(cut,fill))*np.abs(directions[:,2])**2*one_slope
        margin = max(w*2, ends[-1]*.12)
        interior = (stations>margin) & (stations<ends[-1]-margin)
        if interior.any():
            score[~interior] = -1.
        i = int(np.argmax(score))
        if score[i] > best_cut:
            best_cut = score[i]
            west = max(built.ox, x[i]-half)
            east = min(built.ox+built.width*built.pitch, x[i]+half)
            transect = float(z[i]), (float(west),float(east))

    status = "No land route found" if not distance else (
        "Complete" if all(r["stage"]==2 for r in routes) else "Under construction")
    metrics = dict(status=status, length_m=float(distance), max_grade_pct=100*steepest,
                   moved_m3=after["budgets"][-1]["moved_m3"])
    if crossfalls:
        before_m, after_m = np.average(np.concatenate(crossfalls,axis=1),axis=1,
                                       weights=np.concatenate(lengths))
        metrics.update(initial_cross_rise_m=float(before_m), final_cross_rise_m=float(after_m))
    return metrics, transect


def longitudinal_profiles(frames):
    """Draw the same dry road reach at each phase, sampled on the native voxel roofs."""
    from PIL import Image, ImageDraw, ImageFont

    alignments=[(r["id"],_Alignment(r)) for r in _roads(frames[-1])]
    alignments=[entry for entry in alignments if len(entry[1].ends)]
    if not alignments:
        return []
    road_id,line=max(alignments,key=lambda pair:pair[1].ends[-1])
    length=line.ends[-1]
    left,top,right,bottom=85,97,1060,541
    px=np.arange(left,right+1)
    stations=np.linspace(0,length,len(px))
    xyz,_=line.at(stations)
    beds=[_SurveyRoof(frame)(xyz[:,0],xyz[:,2]) for frame in frames]
    design=xyz[:,1]
    low=min(np.min(profile) for profile in [*beds,design])
    high=max(np.max(profile) for profile in [*beds,design])
    pad=max(.5,(high-low)*.11)
    low,high=low-pad,high+pad
    def trace(heights):
        py=bottom-(heights-low)/(high-low)*(bottom-top)
        return list(zip(px.tolist(),np.rint(py).astype(int).tolist()))
    try:
        title_font=ImageFont.truetype("DejaVuSans.ttf",23)
        font=ImageFont.truetype("DejaVuSans.ttf",15)
    except OSError:
        title_font=font=ImageFont.load_default()

    ink="#304039"
    original,bed,pavement="#846b55","#285951","#ae4e30"
    starting=trace(beds[0])
    design_line=trace(design)
    images=[]
    for frame,roof in zip(frames,beds,strict=True):
        route=next((r for r in _roads(frame) if r["id"]==road_id),None)
        grade=(route or {}).get("grading") or {}
        reach=min(length,grade.get("worked_length_m",0))
        working=grade.get("ready") is False
        image=Image.new("RGB",(1120,620),"#f1eddc")
        draw=ImageDraw.Draw(image)
        title="Road profile along the centreline" if len(alignments)==1 else "Road profile along the longest land section"
        draw.text((left,18),title,fill=ink,font=title_font)
        if route:
            status=f"Earthworks at {reach:.0f} of {length:.0f} m" if working else f"Maximum grade {100*np.max(np.abs(line.delta[:,1])/line.lengths):.1f}%"
            draw.text((right,23),status,fill=ink,font=font,anchor="rt")
        draw.text((left,62),"Elevation (m)",fill=ink,font=font)
        draw.rectangle((left,top,right,bottom),fill="#faf7ec")
        for value in np.linspace(low,high,5):
            y=round(bottom-(value-low)/(high-low)*(bottom-top))
            draw.line((left,y,right,y),fill="#e8e4d7")
            draw.text((left-8,y),f"{value:.1f}",fill=ink,font=font,anchor="rm")
        for value in np.linspace(0,length,6):
            x=round(left+value/length*(right-left))
            draw.line((x,bottom,x,bottom+4),fill=ink)
            draw.text((x,bottom+8),f"{value:.0f}",fill=ink,font=font,anchor="mt")
        current=trace(roof)
        draw.polygon([*current,(right,bottom),(left,bottom)],fill="#dfd8c6")
        draw.line(starting,fill=original,width=3)
        legend=[("Starting ground",original)]
        if route:
            draw.line(current,fill=bed,width=3)
            for i in range(0,len(px)-1,17):
                draw.line(design_line[i:i+10],fill=pavement,width=3)
            legend.extend([("Current bed",bed),("Designed pavement",pavement)])
        if working and 0<reach<length:
            x=round(left+reach/length*(right-left))
            for y in range(top+7,bottom,12):
                draw.line((x,y,x,min(y+6,bottom)),fill=ink,width=2)
            draw.polygon([(x-6,top),(x+6,top),(x,top+8)],fill=ink)
        draw.line((left,top,left,bottom,right,bottom),fill=ink,width=1)
        draw.text(((left+right)//2,bottom+36),"Distance along road (m)",fill=ink,font=font,anchor="mt")
        x=right
        for label,color in reversed(legend):
            x-=draw.textlength(label,font=font)
            draw.text((x,62),label,fill=ink,font=font)
            draw.line((x-29,71,x-7,71),fill=color,width=3)
            x-=50
        out=BytesIO()
        image.save(out,format="PNG")
        images.append(out.getvalue())
    return images
