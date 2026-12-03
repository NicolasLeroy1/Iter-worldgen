import { footprintStamp } from "./brushes.js";
import { evaluateDerivedField, evaluateFieldMask } from "./ui/state.js";
// All positions use survey metres. The browser only lights and plots measured fields.
const soils = ["#a9986b", "#ead8a3", "#c7916d", "#786f56", "#aab29e", "#e2dfb6", "#44474e", "#93929b", "#c6ab86", "#c1d9dc", "#a6a29b"];
const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
export const surfaceMinerals = soils.map(rgb);
export const growthLayers = {
  roots: { name: "Racines", color: "#286648", maxDepth: 64 },
  mycelium: { name: "Mycélium", color: "#763d7d", maxDepth: 24 },
  flowers: { name: "Floraison", color: "#b35484", maxDepth: 1 },
  herbs: { name: "Herbacées", color: "#497438", maxDepth: 1 },
  beach_sand: { name: "Sable de plage", color: "#b78a47", maxDepth: 3 },
  snow: { name: "Neige / Glace", color: "#5e97b8", maxDepth: 12 },
  water_table: { name: "Nappe phréatique", color: "#2f7d86", maxDepth: 1 }
};
export function layerReading(layer, value) {
  const fraction = layer === "herbs" || layer === "flowers";
  return ((value ?? 0) * (fraction ? 100 : 1)).toLocaleString("fr", {maximumFractionDigits: 2}) + (fraction ? " %" : " m");
}
const clamp = (x, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, x));
function mix(a, b, t) {
  return a.map((v, k) => v + (b[k] - v) * clamp(t));
}
function bytes(s) {
  return Uint8Array.from(atob(s), c => c.charCodeAt(0));
}
// Records are sorted by parent. Index only row boundaries so a chart section
// visits the contacts it crosses, including when a single parcel is very fine.
function indexRows(field, width, height, sizeOf) {
  const starts = new Uint32Array(height + 1);
  let row = 0;
  for (let n = 0; n < field.length;) {
    const size = sizeOf(field, n), cell = field[n];
    const next = Math.floor(cell / width);
    if (!Number.isInteger(cell) || next < row || next >= height || !Number.isInteger(size)
        || size < 1 || n + size > field.length) throw Error("Contacts de coupe invalides.");
    while (row < next) starts[++row] = n;
    n += size;
  }
  while (row < height) starts[++row] = field.length;
  return starts;
}
export function unpack(data) {
  for (const key of ["elevation", "ash", "rain", "sections", "sculpt"]) data[key] = new Float32Array(bytes(data[key]).buffer);
  for (const key of ["water", "erosion", "terrain_detail", "water_detail", "strata_sections", ...Object.keys(growthLayers)]) {
    if (data[key]) data[key] = new Float32Array(bytes(data[key]).buffer);
  }
  if (data.terrain_detail) data.terrainRows = indexRows(data.terrain_detail, data.width, data.height, (v,n) => 7+2*v[n+6]);
  if (data.water_detail) data.waterRows = indexRows(data.water_detail, data.width, data.height, () => 8);
  data.cover = bytes(data.cover);
  return data;
}
export function paint(data, layer, bearing, habitats = [], overlay = null) {
  const {
    width: w,
    height: h,
    elevation: z,
    cover,
    pitch
  } = data;
  const fieldValues = layer === "field_mask" && overlay?.field
    ? evaluateDerivedField(data, overlay.field)
    : null;
  const fieldWeights = fieldValues ? evaluateFieldMask(fieldValues, overlay) : null;
  const palette = habitats.map(zone => rgb(zone.color));
  const growth = growthLayers[layer];
  const growthColor = growth && rgb(growth.color);
  const growthRange = growth && Math.log1p(growth.maxDepth);
  const land = rgb("#a0b579");
  const canvas = document.createElement("canvas");
  canvas.dataset.layer = layer;
  canvas.width = w;
  canvas.height = h;
  const ctx = canvas.getContext("2d"),
    image = ctx.createImageData(w, h);
  const a = bearing * Math.PI / 180,
    lx = Math.sin(a) * 0.82,
    lz = -Math.cos(a) * 0.82;
  const deep = rgb("#367a80"),
    shelf = rgb("#9dbbb0"),
    surf = rgb("#e1d5ad"),
    woods = rgb("#446f57");
  const dry = rgb("#e8d596"),
    flooded = rgb("#346f78"),
    drift = rgb("#704f53");
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    const i = y * w + x,
      k = i * 4,
      biome = cover[k],
      height = z[i];
    const dx = (z[i + (x < w - 1 ? 1 : 0)] - z[i - (x > 0 ? 1 : 0)]) / (2 * pitch);
    const dz = (z[i + (y < h - 1 ? w : 0)] - z[i - (y > 0 ? w : 0)]) / (2 * pitch);
    const slopeLight = (0.57 - lx * dx - lz * dz) / Math.hypot(dx, 1, dz);
    let color;
    if (!biome) {
      color = mix(shelf, deep, Math.pow(clamp(-height / 52), 0.7));
      const contour = Math.abs((-height + 4) % 8 - 4);
      if (height > -51 && contour < 0.6) color = mix(color, surf, 0.22);
    } else {
      color = mix(palette[biome] || land, woods, cover[k + 3] / 255 * 0.78);
      const seaIce = cover[k + 1] === 9;
      if (seaIce && height < 0) color = mix(deep, surfaceMinerals[9], 0.65);
      if (height > 0 && height < 1.6 && !seaIce) color = mix(surf, color, height / 1.6);
    }
    if (data.model === "massif") color = mix([162, 171, 126], [194, 179, 156], (height - 40) / 240);
    if (layer === "erosion") color = mix([220, 204, 154], data.erosion[i] > 0 ? [93, 78, 88] : [160, 108, 75], Math.abs(data.erosion[i]) / 16);
    if (data.model==="workbench" && biome) color=mix([179,165,126],[117,117,99],Math.max(0,height)/50);
    if (layer === "relief" && height > 0) {
      const soil = cover[k + 1];
      if (soil === 1 || soil === 6 || soil === 10) color = surfaceMinerals[soil];
    }
    if (layer === "water") color = mix([230,223,198], [42,104,144], Math.min(1,Math.log1p(data.water[i])/3));
    if (growthColor) color = mix([236,231,211], growthColor, Math.log1p(data[layer]?.[i] ?? 0) / growthRange);
    if (layer === "relief" && data.beach_sand) color = mix(color, surf, clamp(data.beach_sand[i]*2));
    if (layer === "relief" && data.herbs) color = mix(color, [88,133,61], data.herbs[i]);
    if (layer === "relief" && data.flowers) color = mix(color, [238,150,192], data.flowers[i]);
    if (layer === "relief" && data.snow?.[i] > 0.05) color = mix(color, [236, 244, 249], clamp(data.snow[i] / 0.8));
    if (layer==="relief" && data.water?.[i]>0.05) color=mix(color,shelf,Math.min(1,data.water[i]/1.5));
    if (layer==="sculpt") color=mix([226,222,199],data.sculpt[i]<0?[152,93,72]:[56,124,120],Math.log1p(Math.abs(data.sculpt[i])*3)/3);
    if (layer === "soil" && biome) color = surfaceMinerals[cover[k + 1]];
    if (layer === "rain") color = mix(dry, flooded, (data.rain[i] - 0.45) / 1.15);
    if (layer === "ash") color = mix(mix(shelf, dry, biome ? 0.65 : 0.1), drift, Math.log1p(data.ash[i] * 12) / 3.2);
    if (layer === "slope") {
      const deg = Math.atan(Math.hypot(dx, dz)) * (180 / Math.PI);
      color = deg < 20 ? mix([172, 191, 146], [224, 179, 98], deg / 20) : mix([224, 179, 98], [156, 62, 54], (deg - 20) / 35);
    }
    if (layer === "insolation") {
      const len = Math.hypot(dx, 1, dz) || 1;
      const ins = clamp((-dx * -0.35 + 0.72 - dz * 0.597) / (len * Math.hypot(-0.35, 0.72, 0.597)));
      color = mix([74, 98, 128], [244, 209, 124], ins);
    }
    if (layer === "field_mask" && fieldWeights) {
      color = mix(color, [54, 176, 98], (fieldWeights[i] / 255) * 0.72);
    }
    const interval = biome ? 12 : 10;
    const dist = Math.abs((height % interval + interval) % interval - interval / 2);
    const ink = biome && height > 3 && interval / 2 - dist < Math.min(1.3, Math.hypot(dx, dz) * pitch * 0.4) ? 0.065 : 0;
    const light = clamp(1 + (slopeLight - 0.57) * (biome ? 0.59 : 0.22) - ink, 0.62, 1.27);
    for (let c = 0; c < 3; c++) image.data[k + c] = color[c] * light;
    image.data[k + 3] = 255;
  }
  ctx.putImageData(image, 0, 0);
  if (layer === "relief") for (const plant of data.plants ?? []) {
    const x = plant.cell % w + 0.5 + (plant.offset_m?.[0] ?? 0)/pitch, y = Math.floor(plant.cell / w) + 0.5 + (plant.offset_m?.[1] ?? 0)/pitch;
    const r = Math.max(0.55, plant.radius / pitch);
    ctx.fillStyle = ({weeping:"#c59a41",windswept:"#48756d",bell:"#64adae",shelves:"#cc903c"})[plant.form]
      ?? (plant.species === "tree" ? "#3d6647" : "#b76945");
    ctx.beginPath();
    const theta = plant.bearing*Math.PI/180;
    if (plant.form === "windswept") {
      ctx.ellipse(x-.42*r*Math.sin(theta), y-.42*r*Math.cos(theta), .52*r, .58*r, -theta, 0, Math.PI*2);
    } else ctx.ellipse(x, y, r, r*0.88, theta, 0, Math.PI*2);
    ctx.fill();
  }
  return canvas;
}
export function frame(canvas, data, view) {
  const w = Math.round(canvas.clientWidth),
    h = Math.round(canvas.clientHeight);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  const fit = Math.min(w / data.width, h / data.height);
  const zoom = view?.zoom ?? 1;
  const scale = fit * zoom, ppm = scale / data.pitch;
  const dims = [data.width * data.pitch, data.height * data.pitch];
  const center = dims.map((extent, axis) => {
    const origin = data.origin[axis], mid = origin + extent / 2;
    const half = (axis ? h : w) / (2 * ppm);
    return half >= extent/2 ? mid : clamp(view?.center?.[axis] ?? mid, origin+half, origin+extent-half);
  });
  const left = w/2 - (center[0]-data.origin[0])*ppm, top = h/2 - (center[1]-data.origin[1])*ppm;
  return {
    w, h, scale, left, top, ppm, center, zoom,
    point: (x, z) => [left + (x - data.origin[0]) * ppm, top + (z - data.origin[1]) * ppm],
    world: (x, y) => [data.origin[0] + (x - left) / ppm, data.origin[1] + (y - top) / ppm]
  };
}
export function cell(data, point) {
  const x = Math.floor((point[0] - data.origin[0]) / data.pitch),
    y = Math.floor((point[1] - data.origin[1]) / data.pitch);
  return x >= 0 && y >= 0 && x < data.width && y < data.height ? y * data.width + x : -1;
}
const buildings = {cottage:"Maison",townhouse:"Maison de ville",farm:"Ferme",market:"Halle",
  workshop:"Atelier",mill:"Moulin",storehouse:"Entrepôt",fishery:"Pêcherie",tower:"Tour",
  quay:"Quai",pier:"Jetée",field:"Parcelle cultivée",refuge:"Abri sous roche",fishing_boat:"Bateau de pêche",cargo_boat:"Navire marchand"};
export function structureAt(data, selected) {
  if (!selected) return;
  const found=data.settlements?.structures?.find(b => {
    const theta=b.bearing*Math.PI/180, dx=selected[0]-b.x, dz=selected[1]-b.z;
    return Math.abs(Math.cos(theta)*dx+Math.sin(theta)*dz)<=b.width_m/2
      && Math.abs(-Math.sin(theta)*dx+Math.cos(theta)*dz)<=b.length_m/2;
  });
  if (found) return found;
  const entrance=data.settlements?.routes?.find(r=>r.kind==="cave_path" && r.points.length &&
    Math.hypot(selected[0]-r.points[0][0],selected[1]-r.points[0][2])<=Math.max(1.6,r.width_m));
  if (entrance) return data.settlements.structures.find(b=>b.kind==="refuge" && b.centre_id===entrance.centre_id);
}
function assignedBerths(data,b) {
  return b ? (data.settlements.berths ?? []).filter(a=>a.pier_id===b.id || a.vessel_id===b.id) : [];
}
export function roadAt(data, selected) {
  if (!selected) return;
  let nearest, best = Infinity, layer = -1;
  for (const route of data.settlements?.routes ?? []) {
    if (route.kind !== "road" && route.kind !== "bridge") continue;
    const rank=route.kind==="bridge" && route.stage>0 ? 2 : route.grading?.ready===false ? 0 : 1;
    // At crossings, prefer the built deck and then the first surfaced right of way.
    if (rank<layer || (rank===layer && rank>0)) continue;
    for (let i=1;i<route.points.length;i++) {
      const a=route.points[i-1], b=route.points[i];
      const dx=b[0]-a[0], dz=b[2]-a[2], length2=dx*dx+dz*dz;
      if (!length2) continue;
      const t=clamp(((selected[0]-a[0])*dx+(selected[1]-a[2])*dz)/length2,0,1);
      const x=a[0]+t*dx, z=a[2]+t*dz, distance=(selected[0]-x)**2+(selected[1]-z)**2;
      if (distance>(route.width_m*.5)**2 || (rank===layer && distance>=best)) continue;
      best=distance;
      layer=rank;
      nearest={route,x,z,y:a[1]+t*(b[1]-a[1]),grade:100*Math.abs(b[1]-a[1])/Math.sqrt(length2)};
    }
  }
  return nearest;
}
export function settlementReading(data, selected, format) {
  const b=structureAt(data,selected);
  if (!b) {
    const hit=roadAt(data,selected);
    if (!hit) return "";
    const {route,grade,y}=hit;
    const label=route.kind==="bridge" ? "Pont" : "Route";
    const planned=route.grading?.ready===false;
    const stage=planned ? "terrassement en cours" : ["tracé","en chantier","achevé"][route.stage];
    const advance=planned && route.grading.worked_length_m>0 ?
      " · front des travaux à "+format.format(route.grading.worked_length_m)+" m" : "";
    const damage=route.damage>.01 ? " · dégâts "+Math.round(route.damage*100)+" %" : "";
    return " · "+label+" · "+stage+advance+damage+" · pente longitudinale "+format.format(grade)+" % · "+
      (planned ? "chaussée visée" : route.kind==="bridge" ? "tablier" : "chaussée")+" à "+format.format(y)+" m";
  }
  const stage=b.grading?.ready===false ? "terrassement en cours" : (["tracé","en chantier","achevé"])[b.stage];
  const damage=b.damage>.01 ? " · dégâts "+Math.round(b.damage*100)+" %" : "";
  const access=assignedBerths(data,b).map(a => " · approche "+(a.navigable ? "navigable" : "obstruée")
    +" · profondeur minimale "+format.format(a.depth_m)+" m · tirant d’eau "+format.format(a.draft_m)+" m").join("");
  const chamber=b.kind==="refuge" ? " · sol de la galerie "+format.format(b.base_m)+" m"
    +(typeof b.accessible==="boolean" ? " · chemin depuis la surface "+(b.accessible ? "praticable" : "coupé") : "") : "";
  const targets=b.grading?.targets ?? [];
  const levels=targets.length===1 ? " · assise à "+format.format(targets[0])+" m" :
    targets.length>1 ? " · "+targets.length+" banquettes de "+format.format(Math.min(...targets))+" à "+format.format(Math.max(...targets))+" m" : "";
  return " · "+(buildings[b.kind] ?? b.kind)+" · "+stage+levels+damage+access+chamber;
}
function drawSurfacePlan(ctx, data, frame, selected) {
  const {point,ppm}=frame;
  const focus=structureAt(data,selected);
  for (const route of data.settlements?.routes ?? []) {
    if (route.kind==="cave_path" && route.points.length) {
      const [x,,z]=route.points[0];
      ctx.globalAlpha=1;
      ctx.fillStyle="#615341";
      ctx.beginPath(); ctx.arc(...point(x,z),Math.max(1.65,route.width_m*.5*ppm),0,2*Math.PI); ctx.fill();
      if (focus?.kind!=="refuge" || focus.centre_id!==route.centre_id) continue;
    }
    ctx.beginPath();
    route.points.forEach(([x,,z],i) => {
      const xy=point(x,z);
      if (i) ctx.lineTo(...xy); else ctx.moveTo(...xy);
    });
    ctx.strokeStyle=route.kind==="bridge" ? "#654b35" : "#b39b74";
    ctx.globalAlpha=1-.60*route.damage;
    ctx.lineJoin="round";
    ctx.lineWidth=route.grading?.ready===false ? 1 : Math.max(.65,route.width_m*ppm);
    ctx.setLineDash(route.kind==="cave_path" || route.stage<2 ? [3,2] : []);
    ctx.stroke();
    if (route.grading?.ready===false && route.grading.worked_length_m>0) {
      let reach=route.grading.worked_length_m;
      ctx.setLineDash([]);
      ctx.strokeStyle="#765938";
      ctx.beginPath();
      ctx.moveTo(...point(route.points[0][0],route.points[0][2]));
      for (let i=1;i<route.points.length && reach>0;i++) {
        const a=route.points[i-1], b=route.points[i];
        const length=Math.hypot(b[0]-a[0],b[2]-a[2]);
        if (!length) continue;
        const t=Math.min(1,reach/length);
        ctx.lineTo(...point(a[0]+t*(b[0]-a[0]),a[2]+t*(b[2]-a[2])));
        reach-=length;
      }
      ctx.stroke();
    }
  }
  ctx.setLineDash([]);
  for (const b of data.settlements?.structures ?? []) {
    ctx.save();
    ctx.translate(...point(b.x,b.z));
    ctx.rotate(b.bearing*Math.PI/180);
    const w=b.width_m*ppm, l=b.length_m*ppm;
    if (b.grading?.ready===false) {
      ctx.globalAlpha=1;
      ctx.strokeStyle="#765938";
      ctx.lineWidth=1;
      ctx.setLineDash([3,2]);
      ctx.strokeRect(-w/2,-l/2,w,l);
      ctx.restore();
      continue;
    }
    if (b.kind==="refuge") {
      if (focus?.id===b.id) {
        ctx.strokeStyle="#604c32";
        ctx.lineWidth=1.5;
        ctx.setLineDash([3,2]);
        ctx.strokeRect(-w/2,-l/2,w,l);
      }
      ctx.restore();
      continue;
    }
    if (b.kind==="fishing_boat" || b.kind==="cargo_boat") {
      ctx.globalAlpha=1-.48*b.damage;
      ctx.fillStyle=b.stage===0 ? "#957551" : "#6f5138";
      ctx.beginPath();
      ctx.moveTo(0,-l/2);
      ctx.bezierCurveTo(w*.65,-l*.24,w*.62,l*.32,0,l/2);
      ctx.bezierCurveTo(-w*.62,l*.32,-w*.65,-l*.24,0,-l/2);
      ctx.fill();
      if (b.stage===2 && w>2) {
        ctx.strokeStyle="#c8b699";
        ctx.lineWidth=Math.max(.6,w*.10);
        ctx.beginPath();
        ctx.moveTo(-w*.38,-l*.14); ctx.lineTo(w*.38,-l*.03);
        ctx.stroke();
      }
      ctx.restore();
      continue;
    }
    const dock=b.kind==="quay" || b.kind==="pier";
    const field=b.kind==="field";
    ctx.globalAlpha=1-.55*b.damage;
    ctx.fillStyle=b.stage===0 ? "#9b8c76" : dock ? "#94734c" : field ? "#9d9651" :
      b.kind==="tower" ? "#857b68" : "#966645";
    ctx.fillRect(-w/2,-l/2,w,l);
    if (field && b.crop?.health?.length===5 && b.stage>0) {
      for (let i=0;i<5;i++) {
        const health=b.crop.health[i];
        const mature=b.crop.kind==="vine" ? [82,113,62] : [157,150,81];
        ctx.fillStyle="rgb("+mature.map((c,k)=>Math.round(c*health+[95,76,57][k]*(1-health))).join(",")+")";
        ctx.fillRect(-w/2+i*w/5,-l/2,w/5,l);
      }
    }
    if (b.stage>0 && w>3 && l>3) {
      ctx.strokeStyle="rgba(57,44,33,.7)";
      ctx.lineWidth=Math.min(1.6,w*.12);
      ctx.beginPath();
      if (dock || b.stage===1) {
        for(let z=-l*.35;z<l*.48;z+=Math.max(3,ppm*2.5)) {
          ctx.moveTo(-w/2,z); ctx.lineTo(w/2,z);
        }
      } else if (field) {
        for(let x=-w*.35;x<w*.48;x+=Math.max(2,ppm*1.6)) {
          ctx.moveTo(x,-l/2); ctx.lineTo(x,l/2);
        }
      } else if (b.kind==="tower") {
        ctx.rect(-w*.36,-l*.36,w*.72,l*.72);
      } else {
        ctx.moveTo(0,-l/2); ctx.lineTo(0,l/2);
      }
      ctx.stroke();
    }
    ctx.restore();
  }
  ctx.globalAlpha=1;
  for (const [a,b,c,material] of data.minerals?.triangles ?? []) {
    const cellIndex=cell(data,[(a[0]+b[0]+c[0])/3,(a[2]+b[2]+c[2])/3]);
    if (cellIndex<0 || (a[1]+b[1]+c[1])/3 < data.elevation[cellIndex]) continue;
    ctx.fillStyle=material==="quartz" ? "#c6d6de" : "#a668bc";
    ctx.beginPath();
    ctx.moveTo(...point(a[0],a[2])); ctx.lineTo(...point(b[0],b[2])); ctx.lineTo(...point(c[0],c[2]));
    ctx.closePath(); ctx.fill();
  }
  for (const berth of assignedBerths(data,focus)) {
    ctx.strokeStyle=berth.navigable ? "#21595c" : "#973b34";
    ctx.lineWidth=1.5;
    ctx.setLineDash([5,4]);
    ctx.beginPath();
    berth.approach.forEach(([x,z],i)=>{
      if (i) ctx.lineTo(...point(x,z)); else ctx.moveTo(...point(x,z));
    });
    ctx.stroke();
  }
}
export function draw(canvas, data, raster, focus, point, events, brush, view) {
  const f = frame(canvas, data, view),
    ctx = canvas.getContext("2d");
  const width = raster.width * f.scale,
    height = raster.height * f.scale;
  ctx.clearRect(0, 0, f.w, f.h);
  ctx.drawImage(raster, f.left, f.top, width, height);
  ctx.save();
  ctx.beginPath();
  ctx.rect(f.left, f.top, width, height);
  ctx.clip();
  if (raster.dataset?.layer==="relief" && (data.settlements || data.minerals)) {
    ctx.save();
    drawSurfacePlan(ctx,data,f,point);
    ctx.restore();
  }
  const visible = [Math.max(0,f.left), Math.max(0,f.top), Math.min(f.w,f.left+width), Math.min(f.h,f.top+height)];
  const nice = m => {
    const unit = 10 ** Math.floor(Math.log10(m));
    return (m/unit >= 5 ? 5 : m/unit >= 2 ? 2 : 1)*unit;
  };
  const spacing = view ? nice(160 / f.ppm) : focus < 0 ? 500 : 100;
  const [west,north] = f.world(visible[0],visible[1]), [east,south] = f.world(visible[2],visible[3]);
  ctx.strokeStyle = "rgba(235,240,215,.18)";
  ctx.fillStyle = "#e1e9d8";
  ctx.lineWidth = 1;
  ctx.font = "10px monospace";
  for (let x = Math.ceil(west / spacing) * spacing; x < east; x += spacing) {
    const [sx] = f.point(x, 0);
    ctx.beginPath();
    ctx.moveTo(sx, f.top);
    ctx.lineTo(sx, f.top + height);
    ctx.stroke();
    if (sx > visible[0] + 55) ctx.fillText(String(Number(x.toFixed(5))), sx + 3, visible[1] + 13);
  }
  for (let z = Math.ceil(north / spacing) * spacing; z < south; z += spacing) {
    const [, sy] = f.point(0, z);
    ctx.beginPath();
    ctx.moveTo(f.left, sy);
    ctx.lineTo(f.left + width, sy);
    ctx.stroke();
    if (sy > visible[1] + 34) ctx.fillText(String(Number(z.toFixed(5))), visible[0] + 5, sy - 4);
  }
  if (focus < 0) {
    ctx.font = "italic 17px Georgia";
    ctx.textAlign = "left";
    ctx.lineJoin = "round";
    data.regions.forEach(pin => {
      const [x, y] = f.point(pin.x, pin.z);
      ctx.strokeStyle = "#f1eedb";
      ctx.lineWidth = 3.3;
      ctx.fillStyle = "#27423a";
      ctx.strokeText(pin.name, x + 7, y - 10);
      ctx.fillText(pin.name, x + 7, y - 10);
    });
  }
  function mark(event, preview) {
    const [cx, cy] = f.point(event.x, event.z),
      rad = event.radius * f.ppm,
      angle = (event.bearing - 90) * Math.PI / 180;
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(angle);
    ctx.strokeStyle = event.kind === "ash" ? "#7a3d32" : "#1c5f78";
    ctx.lineWidth = preview ? 2 : 1.5;
    ctx.fillStyle = event.kind === "ash" ? "#cd86602a" : "#70bad132";
    ctx.setLineDash(preview ? [4, 4] : [2, 4]);
    ctx.beginPath();
    if (event.kind==="sculpt") ctx.arc(0,0,rad,0,Math.PI*2);
    else ctx.ellipse(rad * 0.35, 0, rad, rad * 0.45, 0, 0, Math.PI * 2);
    const stamp = event.form && footprintStamp(event.brushKind, event.form, event.spread, event.flowering);
    if (stamp) {
      ctx.globalAlpha = .65;
      ctx.drawImage(stamp, -rad, -rad, 2*rad, 2*rad);
      ctx.globalAlpha = 1;
    } else ctx.fill();
    ctx.stroke();
    ctx.setLineDash([]);
    if (event.directed !== false) {
      ctx.beginPath();
      ctx.moveTo(0, 0);
      ctx.lineTo(rad * 0.7, 0);
      ctx.lineTo(rad * 0.7 - 5, -3);
      ctx.stroke();
    }
    ctx.restore();
  }
  for (const event of events) mark(event, false);
  if (brush) mark(brush, true);
  const [px, py] = f.point(...point);
  ctx.strokeStyle = "#e9e9cf";
  ctx.lineWidth = 1;
  ctx.setLineDash([6, 7]);
  ctx.beginPath();
  ctx.moveTo(f.left, py);
  ctx.lineTo(f.left + width, py);
  ctx.stroke();
  ctx.setLineDash([]);
  ctx.fillStyle = "#24483d";
  ctx.beginPath();
  ctx.arc(px, py, 4, 0, 2 * Math.PI);
  ctx.fill();
  ctx.stroke();
  // A true north arrow and a measured scale stay inside the map neatline.
  const ax = visible[2] - 36, ay = visible[1] + 44;
  ctx.textAlign = "center";
  ctx.font = "bold 13px Georgia";
  ctx.fillStyle = "#f0efd8";
  ctx.fillText("N", ax, ay - 12);
  ctx.beginPath();
  ctx.moveTo(ax, ay - 7);
  ctx.lineTo(ax - 6, ay + 14);
  ctx.lineTo(ax, ay + 9);
  ctx.fill();
  ctx.fillStyle = "#294c43";
  ctx.beginPath();
  ctx.moveTo(ax, ay - 7);
  ctx.lineTo(ax + 6, ay + 14);
  ctx.lineTo(ax, ay + 9);
  ctx.fill();
  const len = nice(Math.min(view ? 120/f.ppm : focus < 0 ? 500 : 100, data.width * data.pitch / 4));
  const bx = visible[0] + 16, by = visible[3] - 16;
  ctx.fillStyle = "#ecedda";
  ctx.fillRect(bx - 6, by - 17, len * f.ppm + 15, 23);
  ctx.fillStyle = "#2c5146";
  ctx.fillRect(bx, by, len * f.ppm, 2);
  ctx.textAlign = "left";
  ctx.font = "11px monospace";
  ctx.fillText(len + " m", bx, by - 4);
  ctx.restore();
}
export function profile(canvas, data, index) {
  const ctx = canvas.getContext("2d"),
    w = canvas.width,
    h = canvas.height;
  const row = Math.floor(index / data.width) * data.width;
  const slice = data.elevation.subarray(row, row + data.width);
  const low = Math.min(0, ...slice),
    high = Math.max(15, ...slice);
  const sy = v => h - 3 - (v - low) / (high - low) * (h - 6);
  ctx.clearRect(0, 0, w, h);
  ctx.fillStyle = "#d4e4dc";
  ctx.fillRect(0, sy(0), w, h - sy(0));
  ctx.beginPath();
  for (let x = 0; x < w; x++) ctx.lineTo(x, sy(slice[Math.round(x / (w - 1) * (slice.length - 1))]));
  ctx.strokeStyle = "#446c59";
  ctx.lineWidth = 1.5;
  ctx.stroke();
  const sx = (index - row) / data.width * w;
  ctx.fillStyle = "#ad694a";
  ctx.beginPath();
  ctx.arc(sx, sy(data.elevation[index]), 3, 0, Math.PI * 2);
  ctx.fill();
}
// Native settlement mesh XYZ values are relative to the centre of the survey in XZ.
function settlementSection(ctx, vertices, plane, sx, sy) {
  ctx.beginPath();
  for (let tri = 0; tri + 26 < vertices.length; tri += 27) {
    let first = true;
    for (let edge = 0; edge < 3; edge++) {
      const a = tri + 9*edge, b = tri + 9*((edge+1)%3);
      const za = vertices[a+2], zb = vertices[b+2];
      if (plane < Math.min(za,zb) || plane >= Math.max(za,zb)) continue;
      const t = (plane-za)/(zb-za);
      const x = sx(vertices[a] + t*(vertices[b]-vertices[a]));
      const y = sy(vertices[a+1] + t*(vertices[b+1]-vertices[a+1]));
      if (first) ctx.moveTo(x,y); else ctx.lineTo(x,y);
      first = false;
    }
  }
  ctx.strokeStyle = "#5b402c";
  ctx.lineWidth = 1.5;
  ctx.stroke();
}

export function section(canvas, data, index, span, { seaFillsCaves = true, showSurfaceWater = false, z = null, elevationRange, settlementVertices } = {}) {
  const ctx = canvas.getContext("2d"),
    w = canvas.width,
    h = canvas.height;
  const start = Math.floor(index / data.width) * data.width;
  const bed = data.elevation.slice(start, start + data.width);
  const runs = data.sections,
    first = runs.findIndex((v, n) => n % 5 === 0 && v >= start);
  let end = first;
  if (first >= 0) while (end < runs.length && runs[end] < start + data.width) {
    bed[runs[end] - start] = runs[end + 1];
    end += 5;
  }
  const width = span ? clamp(Math.round(span / data.pitch), 2, data.width) : data.width;
  const left = clamp(index - start - Math.floor(width / 2), 0, data.width - width);
  const surface = data.elevation.subarray(start + left, start + left + width);
  const water = showSurfaceWater && data.water?.subarray(start + left, start + left + width);
  let ceiling = Math.max(15, ...(water ? surface.map((height, i) => height + water[i]) : surface)) + 6;
  let lowerContact = Math.min(-15, ...bed.subarray(left, left + width));
  for (let n = first; n >= 0 && n < end; n += 5) {
    if (runs[n] >= start + left && runs[n] < start + left + width) lowerContact = Math.min(lowerContact, runs[n + 2]);
  }
  const row = start / data.width, pitch = data.pitch;
  const sliceZ = z == null ? 0.5*pitch : z - data.origin[1] - row*pitch;
  const detail = data.terrain_detail, pools = data.water_detail;
  const visible = (field,n) => field[n] >= start+left && field[n] < start+left+width &&
      field[n+2] <= sliceZ && sliceZ < field[n+4];
  const contacts = [], waters = [], resolved = new Set();
  for (let n=data.terrainRows?.[row] ?? 0; n<(data.terrainRows?.[row+1] ?? 0); n+=7+2*detail[n+6]) {
    if (!visible(detail,n)) continue;
    contacts.push(n);
    ceiling = Math.max(ceiling,detail[n+5]+6);
    lowerContact = Math.min(lowerContact,detail[n+5],detail[n+6] ? detail[n+7] : Infinity);
  }
  for (let n=data.waterRows?.[row] ?? 0; n<(data.waterRows?.[row+1] ?? 0); n+=8) {
    resolved.add(pools[n]);
    if (!visible(pools,n)) continue;
    waters.push(n);
    ceiling = Math.max(ceiling,pools[n+6]+6);
    lowerContact = Math.min(lowerContact,pools[n+5]);
  }
  const floor = elevationRange?.[0] ?? lowerContact - 8,
    l = 50,
    r = w - 12,
    t = 12,
    b = h - 30;
  ceiling = elevationRange?.[1] ?? ceiling;
  const sy = y => b - (y - floor) / (ceiling - floor) * (b - t),
    sx = x => l + (x - left) / width * (r - l);
  const step = (r - l) / width;
  ctx.fillStyle = "#f8f2d9";
  ctx.fillRect(0, 0, w, h);
  ctx.save();
  ctx.beginPath();
  ctx.rect(l, t, r-l, b-t);
  ctx.clip();
  ctx.fillStyle = "#8bb8b2";
  ctx.fillRect(l, sy(0), r - l, b - sy(0));
  for (let i = left; i < left + width; i++) {
    ctx.fillStyle = "#a79677";
    ctx.fillRect(sx(i), sy(bed[i]), step + 0.5, b - sy(bed[i]));
    if (data.cover[4 * (i + start)] === 7 && data.elevation[i + start] < 0) {
      ctx.fillStyle = soils[9];
      ctx.fillRect(sx(i), sy(-0.012), step + 0.5, Math.max(1, sy(-1.8) - sy(-0.012)));
    }
  }
  if (data.strata_sections) {
    const strata = data.strata_sections;
    for (let n = 0; n + 3 < strata.length; n += 4) {
      const cellIdx = strata[n];
      if (cellIdx < start + left || cellIdx >= start + left + width) continue;
      const lo = Math.max(floor, strata[n + 1]), hi = strata[n + 2], mat = Math.round(strata[n + 3]) - 1;
      if (hi <= lo || mat < 0 || mat >= soils.length) continue;
      ctx.fillStyle = soils[mat];
      ctx.fillRect(sx(cellIdx - start), sy(hi), step + 0.5, Math.max(1, sy(lo) - sy(hi)));
    }
  }
  for (let n = first; n >= 0 && n < end; n += 5) {
    if (runs[n] < start + left || runs[n] >= start + left + width) continue;
    const x = sx(runs[n] - start),
      base = runs[n + 1],
      lo = Math.max(floor, runs[n + 2]);
    const material = runs[n + 4],
      hi = material < 0 ? Math.min(base, runs[n + 3]) : runs[n + 3];
    if (hi <= lo) continue;
    ctx.fillStyle = material < 0 ? "#f8f2d9" : soils[material];
    ctx.fillRect(x, sy(hi), step + 0.5, Math.max(1, sy(lo) - sy(hi)));
    if (material < 0 && seaFillsCaves && lo < 0) {
      ctx.fillStyle = "#8bb8b2";
      ctx.fillRect(x, sy(Math.min(hi, 0)), step + 0.5, sy(lo) - sy(Math.min(hi, 0)));
    }
  }
  for (const n of contacts) {
    const x = sx(detail[n]-start+detail[n+1]/pitch), dx = (detail[n+3]-detail[n+1])/pitch*step;
    const roof = sy(detail[n+5]);
    ctx.fillStyle = "#f8f2d9";
    ctx.fillRect(x,t,dx,b-t);
    if (detail[n+5]<0) {
      ctx.fillStyle = "#8bb8b2";
      ctx.fillRect(x,sy(0),dx,roof-sy(0));
    }
    ctx.fillStyle = "#a79677";
    ctx.fillRect(x,roof,dx,b-roof);
    for (let j=0; j<detail[n+6]; j++) {
      const lo = detail[n+7+2*j], hi = detail[n+8+2*j];
      ctx.fillStyle = "#f8f2d9";
      ctx.fillRect(x,sy(hi),dx,sy(lo)-sy(hi));
    }
  }
  ctx.fillStyle = "#528fa7";
  for (const n of waters) {
    if (!showSurfaceWater && pools[n+7]) continue;
    const x = sx(pools[n]-start+pools[n+1]/pitch), dx = (pools[n+3]-pools[n+1])/pitch*step;
    ctx.fillRect(x,sy(pools[n+6]),dx,sy(pools[n+5])-sy(pools[n+6]));
  }
  if (water) {
    ctx.fillStyle = "#528fa7";
    for (let i = 0; i < water.length; i++) {
      if (water[i] <= 0.01 || resolved.has(start+left+i)) continue;
      const top = sy(surface[i] + water[i]);
      ctx.fillRect(sx(left + i), top, step + 0.5, Math.max(1, sy(surface[i]) - top));
    }
  }
  if (settlementVertices?.length) {
    const plane = (row-data.height/2)*pitch + sliceZ;
    settlementSection(ctx, settlementVertices, plane, x => sx(x/pitch+data.width/2), sy);
  }
  ctx.restore();
  const interval = (ceiling-floor) / Math.max(2, (b-t) / 30);
  const decade = 10 ** Math.floor(Math.log10(interval));
  const grid = decade * [1,2,5,10].find(step => step*decade >= interval);
  ctx.font = "11px monospace";
  ctx.fillStyle = "#375047";
  ctx.textAlign = "right";
  const firstTick = Math.ceil(floor / grid) * grid;
  const tickCount = Math.min(Math.ceil((ceiling-firstTick)/grid), h);
  for (let tick = 0; tick < tickCount; tick++) {
    const y = firstTick + tick*grid;
    ctx.fillText(Number(y.toPrecision(8)) + " m", l - 5, sy(y) + 4);
    ctx.strokeStyle = y === 0 ? "#406d72" : "#435b4724";
    ctx.beginPath();
    ctx.moveTo(l, sy(y));
    ctx.lineTo(r, sy(y));
    ctx.stroke();
  }
  ctx.textAlign = "center";
  for (let i = 0; i <= 4; i++) {
    const x = left + Math.round((width - 1) * i / 4);
    ctx.fillText(Math.round(data.origin[0] + (x + 0.5) * data.pitch) + " m", clamp(sx(x), l + 22, r - 23), h - 9);
  }
  ctx.strokeStyle = "#a05c41";
  ctx.setLineDash([3, 5]);
  ctx.beginPath();
  ctx.moveTo(sx(index - start), t);
  ctx.lineTo(sx(index - start), b);
  ctx.stroke();
  ctx.setLineDash([]);
  return [floor, ceiling];
}
