// All positions use survey metres. The browser only lights and plots measured fields.
const soils = ["#a9986b", "#ead8a3", "#c7916d", "#786f56", "#aab29e", "#e2dfb6", "#787985", "#93929b", "#c6ab86", "#c1d9dc", "#917762"];
const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
const minerals = soils.map(rgb);
export const growthLayers = {
  roots: { name: "Racines", color: "#286648", maxDepth: 64 },
  mycelium: { name: "Mycélium", color: "#763d7d", maxDepth: 24 }
};
const clamp = (x, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, x));
function mix(a, b, t) {
  return a.map((v, k) => v + (b[k] - v) * clamp(t));
}
function bytes(s) {
  return Uint8Array.from(atob(s), c => c.charCodeAt(0));
}
export function unpack(data) {
  for (const key of ["elevation", "ash", "rain", "sections", "sculpt"]) data[key] = new Float32Array(bytes(data[key]).buffer);
  for (const key of ["water", "erosion", "roots", "mycelium"]) {
    if (data[key]) data[key] = new Float32Array(bytes(data[key]).buffer);
  }
  data.cover = bytes(data.cover);
  return data;
}
export function paint(data, layer, bearing, habitats = []) {
  const {
    width: w,
    height: h,
    elevation: z,
    cover,
    pitch
  } = data;
  const palette = habitats.map(zone => rgb(zone.color));
  const growth = growthLayers[layer];
  const growthColor = growth && rgb(growth.color);
  const growthRange = growth && Math.log1p(growth.maxDepth);
  const land = rgb("#a0b579");
  const canvas = document.createElement("canvas");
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
      if (seaIce && height < 0) color = mix(deep, minerals[9], 0.65);
      if (height > 0 && height < 1.6 && !seaIce) color = mix(surf, color, height / 1.6);
    }
    if (data.model === "massif") color = mix([162, 171, 126], [194, 179, 156], (height - 40) / 240);
    if (layer === "erosion") color = mix([220, 204, 154], data.erosion[i] > 0 ? [93, 78, 88] : [160, 108, 75], Math.abs(data.erosion[i]) / 16);
    if (data.model==="workbench" && biome) color=mix([179,165,126],[117,117,99],Math.max(0,height)/50);
    if (layer === "water") color = mix([230,223,198], [42,104,144], Math.min(1,Math.log1p(data.water[i])/3));
    if (growthColor) color = mix([236,231,211], growthColor, Math.log1p(data[layer]?.[i] ?? 0) / growthRange);
    if (layer==="relief" && data.water?.[i]>0.05) color=mix(color,shelf,Math.min(1,data.water[i]/1.5));
    if (layer==="sculpt") color=mix([226,222,199],data.sculpt[i]<0?[152,93,72]:[56,124,120],Math.log1p(Math.abs(data.sculpt[i])*3)/3);
    if (layer === "soil" && biome) color = minerals[cover[k + 1]];
    if (layer === "rain") color = mix(dry, flooded, (data.rain[i] - 0.45) / 1.15);
    if (layer === "ash") color = mix(mix(shelf, dry, biome ? 0.65 : 0.1), drift, Math.log1p(data.ash[i] * 12) / 3.2);
    const interval = biome ? 12 : 10;
    const dist = Math.abs((height % interval + interval) % interval - interval / 2);
    const ink = biome && height > 3 && interval / 2 - dist < Math.min(1.3, Math.hypot(dx, dz) * pitch * 0.4) ? 0.065 : 0;
    const light = clamp(1 + (slopeLight - 0.57) * (biome ? 0.59 : 0.22) - ink, 0.62, 1.27);
    for (let c = 0; c < 3; c++) image.data[k + c] = color[c] * light;
    image.data[k + 3] = 255;
  }
  ctx.putImageData(image, 0, 0);
  return canvas;
}
export function frame(canvas, data) {
  const w = Math.round(canvas.clientWidth),
    h = Math.round(canvas.clientHeight);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  const scale = Math.min(w / data.width, h / data.height);
  const left = (w - data.width * scale) / 2,
    top = (h - data.height * scale) / 2;
  const ppm = scale / data.pitch;
  return {
    w,
    h,
    scale,
    left,
    top,
    ppm,
    point: (x, z) => [left + (x - data.origin[0]) * ppm, top + (z - data.origin[1]) * ppm],
    world: (x, y) => [data.origin[0] + (x - left) / ppm, data.origin[1] + (y - top) / ppm]
  };
}
export function cell(data, point) {
  const x = Math.floor((point[0] - data.origin[0]) / data.pitch),
    y = Math.floor((point[1] - data.origin[1]) / data.pitch);
  return x >= 0 && y >= 0 && x < data.width && y < data.height ? y * data.width + x : -1;
}
export function draw(canvas, data, raster, focus, point, events, brush) {
  const f = frame(canvas, data),
    ctx = canvas.getContext("2d");
  const width = raster.width * f.scale,
    height = raster.height * f.scale;
  ctx.clearRect(0, 0, f.w, f.h);
  ctx.drawImage(raster, f.left, f.top, width, height);
  ctx.save();
  ctx.beginPath();
  ctx.rect(f.left, f.top, width, height);
  ctx.clip();
  const spacing = focus < 0 ? 500 : 100;
  ctx.strokeStyle = "rgba(235,240,215,.18)";
  ctx.fillStyle = "#e1e9d8";
  ctx.lineWidth = 1;
  ctx.font = "10px monospace";
  for (let x = Math.ceil(data.origin[0] / spacing) * spacing; x < data.origin[0] + raster.width * data.pitch; x += spacing) {
    const [sx] = f.point(x, 0);
    ctx.beginPath();
    ctx.moveTo(sx, f.top);
    ctx.lineTo(sx, f.top + height);
    ctx.stroke();
    if (sx > f.left + 55) ctx.fillText(String(x), sx + 3, f.top + 13);
  }
  for (let z = Math.ceil(data.origin[1] / spacing) * spacing; z < data.origin[1] + raster.height * data.pitch; z += spacing) {
    const [, sy] = f.point(0, z);
    ctx.beginPath();
    ctx.moveTo(f.left, sy);
    ctx.lineTo(f.left + width, sy);
    ctx.stroke();
    if (sy > f.top + 34) ctx.fillText(String(z), f.left + 5, sy - 4);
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
    ctx.fill();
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
  const ax = f.left + width - 36,
    ay = f.top + 44;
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
  const ideal = Math.min(focus < 0 ? 500 : 100, data.width * data.pitch / 4);
  const unit = 10 ** Math.floor(Math.log10(ideal));
  const len = (ideal/unit >= 5 ? 5 : ideal/unit >= 2 ? 2 : 1)*unit,
    bx = f.left + 16,
    by = f.top + height - 16;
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
export function section(canvas, data, index, span, { seaFillsCaves = true, showSurfaceWater = false } = {}) {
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
  const ceiling = Math.max(15, ...(water ? surface.map((height, i) => height + water[i]) : surface)) + 6;
  let lowerContact = Math.min(-15, ...bed.subarray(left, left + width));
  for (let n = first; n >= 0 && n < end; n += 5) {
    if (runs[n] >= start + left && runs[n] < start + left + width) lowerContact = Math.min(lowerContact, runs[n + 2]);
  }
  const floor = lowerContact - 8,
    l = 50,
    r = w - 12,
    t = 12,
    b = h - 30;
  const sy = y => b - (y - floor) / (ceiling - floor) * (b - t),
    sx = x => l + (x - left) / width * (r - l);
  const step = (r - l) / width;
  ctx.fillStyle = "#f8f2d9";
  ctx.fillRect(0, 0, w, h);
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
  if (water) {
    ctx.fillStyle = "#528fa7";
    for (let i = 0; i < water.length; i++) {
      if (water[i] <= 0.01) continue;
      const top = sy(surface[i] + water[i]);
      ctx.fillRect(sx(left + i), top, step + 0.5, Math.max(1, sy(surface[i]) - top));
    }
  }
  const grid = ceiling - floor > 100 ? 25 : 10;
  ctx.font = "11px monospace";
  ctx.fillStyle = "#375047";
  ctx.textAlign = "right";
  for (let y = Math.ceil(floor / grid) * grid; y < ceiling; y += grid) {
    ctx.fillText(y + " m", l - 5, sy(y) + 4);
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
}
