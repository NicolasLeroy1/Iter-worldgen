import { voxelGeometry } from "./voxels.js";
import { surfaceMinerals } from "./map.js";
import { pickTerrainRay, sampleElevation } from "./ui/viewport.js";
// The terrain and the section contacts share the survey's X/Z grid, in metres.
const minerals = surfaceMinerals.map(color => color.map(channel => channel / 255));
const waterColor = [0.24, 0.49, 0.52];
const sandColor = [0.84, 0.77, 0.59];
const caveColor = [0.78, 0.48, 0.23];
const SHADOW_SIZE = 2048;
const verticesPerFace = 4;
const stride = 9;
const startYaw = 0.78;
const startPitch = 0.7;
const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

function bytes(field) {
  if (typeof field !== "string") return field;
  const raw = atob(field);
  const result = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) result[i] = raw.charCodeAt(i);
  return result;
}

function floats(field) {
  return typeof field === "string" ? new Float32Array(bytes(field).buffer) : field;
}

function terrainData(survey) {
  const {width, height, pitch, origin} = survey;
  const elevation = floats(survey.elevation);
  const water = floats(survey.water);
  const cover = bytes(survey.cover);
  const sections = floats(survey.sections) ?? [];
  const size = width * height;
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 2 || height < 2 ||
      width > 1025 || height > 1025 || !Number.isFinite(pitch) || pitch <= 0 ||
      elevation?.length !== size || cover?.length !== size * 4 ||
      (water && water.length !== size) || sections.length % 5) {
    throw new Error("Le relevé 3D est incomplet.");
  }
  let low = Infinity;
  let high = -Infinity;
  for (const altitude of elevation) {
    if (!Number.isFinite(altitude)) throw new Error("Altitude 3D non valide.");
    low = Math.min(low, altitude);
    high = Math.max(high, altitude);
  }
  const plants = survey.plants ?? [];
  for (const plant of plants) {
    high = Math.max(high, (plant.ground_m ?? elevation[plant.cell]) + plant.height);
    low = Math.min(low, (plant.ground_m ?? elevation[plant.cell]) - (plant.root_depth || 0));
  }
  const caves = new Map();
  for (let i = 0; i < sections.length; i += 5) {
    const cell = sections[i];
    const bottom = sections[i + 2];
    const ceiling = sections[i + 3];
    const material = sections[i + 4];
    if (material !== -1 || !Number.isInteger(cell) || cell < 0 || cell >= size) continue;
    const top = Math.min(ceiling, elevation[cell]);
    if (!Number.isFinite(bottom) || !Number.isFinite(top) || top <= bottom) continue;
    const interval = [bottom, top];
    if (caves.has(cell)) caves.get(cell).push(interval);
    else caves.set(cell, [interval]);
    low = Math.min(low, bottom);
  }
  for (const intervals of caves.values()) intervals.sort(([a], [b]) => a - b);
  const detail = new Map();
  let hasCaves=caves.size>0;
  const records = floats(survey.terrain_detail) ?? [];
  for (let n = 0; n < records.length;) {
    const [cell, x0, z0, x1, z1, roof, count] = records.subarray(n, n+7);
    if (!Number.isInteger(cell) || cell < 0 || cell >= size || !(x0 < x1 && z0 < z1) ||
        !Number.isInteger(count) || count < 0 || n + 7 + 2*count > records.length) {
      throw new Error("Géométrie locale incomplète.");
    }
    const gaps = [];
    hasCaves ||= count>0;
    n += 7;
    for (let j = 0; j < count; j++, n+=2) gaps.push([records[n],records[n+1]]);
    if (!detail.has(cell)) detail.set(cell, []);
    detail.get(cell).push({x0,z0,x1,z1,roof,gaps});
    low = Math.min(low, roof, gaps[0]?.[0] ?? roof);
    high = Math.max(high, roof);
  }
  const pools = floats(survey.water_detail) ?? [];
  if (pools.length % 8) throw new Error("Relevé des eaux incomplet.");
  for (let n = 0; n < pools.length; n += 8) {
    const [cell, x0, z0, x1, z1, floor, head, sky] = pools.subarray(n, n+8);
    if (!Number.isInteger(cell) || cell < 0 || cell >= size || !(x0 >= 0 && z0 >= 0 &&
        x0 <= x1 && z0 <= z1 && x1 <= pitch && z1 <= pitch && Number.isFinite(floor) &&
        Number.isFinite(head) && head >= floor && (sky === 0 || sky === 1)))
      throw new Error("Compartiment d’eau hors du terrain.");
    low = Math.min(low, floor);
    high = Math.max(high, head);
    hasCaves ||= sky === 0;
  }
  return {
    graded:[...(survey.budgets ?? []), ...(survey.strokes_applied ?? [])]
      .some(report => report.structures_started !== undefined && report.moved_m3 > 0),
    worldCenter:[(origin?.[0] ?? 0)+width*pitch/2,(low+high)/2,(origin?.[1] ?? 0)+height*pitch/2], unit:1,
    width, height, pitch, elevation, water, pools, cover, caves, hasCaves, detail, plants, heads:floats(survey.water_head), herbs: floats(survey.herbs), flowers: floats(survey.flowers),
    beach_sand: floats(survey.beach_sand), snow: floats(survey.snow), seaLevel: survey.recipe?.sea_level ?? 0,
    refuges:(survey.settlements?.structures ?? []).filter(b=>b.kind==="refuge"),
    centerY: (low + high) / 2,
    radius: Math.hypot(width * pitch, height * pitch, high - low) / 2,
    domain: [width, height, pitch, ...(origin ?? [])].join(","),
  };
}

function canopyShadows({plants, width, height, elevation, pitch}) {
  if (!plants.length) return null;
  const shade = new Float32Array(width * height);
  for (const plant of plants) {
    const x = plant.cell % width + (plant.offset_m?.[0] ?? 0)/pitch, z = Math.floor(plant.cell / width) + (plant.offset_m?.[1] ?? 0)/pitch;
    const r = Math.max(.5, plant.radius/pitch), crown = .72*plant.height/pitch;
    const reach = Math.ceil(r + crown*1.5);
    for (let row = Math.max(0,Math.ceil(z-reach)); row <= Math.min(height-1,z+reach); row++) {
      for (let col = Math.max(0,Math.ceil(x-reach)); col <= Math.min(width-1,x+reach); col++) {
        const i = row*width+col, dx = col-x, dz = row-z;
        const above = crown + (elevation[plant.cell]-elevation[i])/pitch;
        const d = Math.hypot(dx+.51*above, dz-.48*above)/r;
        const shadow = above > 0 ? .33*clamp((1.1-d)*2.1,0,1) : 0;
        const contact = .48*clamp(1-Math.hypot(dx,dz)/Math.max(.7,r*.29),0,1);
        shade[i] = Math.max(shade[i], contact, shadow);
      }
    }
  }
  return shade;
}

// Draw the same rectangular material columns used for local voxel queries. At a
// coarse/fine boundary each neighbour contributes its own interval of the face.
function contactGeometry(terrain, interior=false) {
  const {width,height,pitch,elevation,cover,caves,detail,centerY} = terrain;
  const patches = new Map();
  const solids = (roof,gaps) => {
    let lo = -Infinity;
    const bands = [];
    for (const [bottom,top] of gaps) {
      if (bottom > lo) bands.push([lo,bottom]);
      lo=top;
    }
    if (roof>lo) bands.push([lo,roof]);
    return bands;
  };
  const cellBands = i => solids(elevation[i],caves.get(i) ?? []);
  const bin = (axis,v) => {
    let lo=0, hi=axis.length-1;
    while (lo+1<hi) {const mid=(lo+hi)>>1; if (axis[mid]<=v) lo=mid; else hi=mid;}
    return lo;
  };
  const regular = {xs:[0,pitch],zs:[0,pitch]};
  for (const [i,rects] of detail) {
    const xs=Array.from(new Set([0,pitch,...rects.flatMap(r=>[r.x0,r.x1])])).sort((a,b)=>a-b);
    const zs=Array.from(new Set([0,pitch,...rects.flatMap(r=>[r.z0,r.z1])])).sort((a,b)=>a-b);
    const nx=xs.length-1;
    const bands=Array(nx*(zs.length-1)).fill(cellBands(i));
    for (const r of rects) {
      const col=bin(xs,r.x0), row=bin(zs,r.z0), material=solids(r.roof,r.gaps);
      for (let z=row; zs[z]<r.z1; z++)
        for (let x=col; xs[x]<r.x1; x++) bands[z*nx+x]=material;
    }
    patches.set(i,{xs,zs,bands});
  }
  function visit(emit) {
    for (let i=0;i<elevation.length;i++) {
      const col=i%width,row=Math.floor(i/width);
      const ox=(col-width/2)*pitch, oz=(row-height/2)*pitch;
      const {xs,zs,bands}=patches.get(i) ?? regular, nx=xs.length-1;
      const fallback=bands ? null : cellBands(i);
      for(let z=0;z+1<zs.length;z++) for(let x=0;x<nx;x++) {
        const [x0,x1,z0,z1]=[xs[x],xs[x+1],zs[z],zs[z+1]];
        const local=bands?.[z*nx+x] ?? fallback;
        for(const [lo,hi] of local) {
          const plane=(y,up)=>emit(i,[[ox+x0,y,oz+z0],[ox+x0,y,oz+z1],[ox+x1,y,oz+z1],[ox+x1,y,oz+z0]],[0,up,0]);
          if (!interior || hi<local.at(-1)[1]) plane(hi,1);
          if(Number.isFinite(lo)) plane(lo,-1);
        }
        for(const [axis,sign] of [[0,-1],[0,1],[1,-1],[1,1]]) {
          const edge=axis===0?(sign<0?x0:x1):(sign<0?z0:z1);
          const outer=edge===0 || edge===pitch;
          const nc=col+(outer&&axis===0?sign:0),nr=row+(outer&&axis===1?sign:0);
          if(nc<0||nc>=width||nr<0||nr>=height) continue;
          const ni=nr*width+nc, next=patches.get(ni) ?? regular;
          const across=axis===0?next.zs:next.xs;
          const along=axis===0?next.xs:next.zs;
          const idx=outer?(sign<0?along.length-2:0):(axis===0?x:z)+sign;
          const a0=axis===0?z0:x0,a1=axis===0?z1:x1;
          for(let j=bin(across,a0);across[j]<a1;j++) {
            const a=Math.max(a0,across[j]),b=Math.min(a1,across[j+1]);
            const k=axis===0?j*(next.xs.length-1)+idx:idx*(next.xs.length-1)+j;
            const adjacent=next.bands?.[k] ?? cellBands(ni);
            const point=(v,y)=>axis===0?[ox+edge,y,oz+v]:[ox+v,y,oz+edge];
            const wall=(low,high)=>{
              if (interior) high=Math.min(high,adjacent.at(-1)[1]);
              if (low<high) emit(i,[point(a,low),point(b,low),point(b,high),point(a,high)],axis===0?[sign,0,0]:[0,0,sign]);
            };
            for(const [lo,hi] of local) {
              let left=lo;
              for(const [u,v] of adjacent) {
                if(u>=hi) break;
                if(u>left) wall(left,u);
                left=Math.max(left,v);
              }
              if(left<hi) wall(left,hi);
            }
          }
        }
      }
    }
  }
  let faces=0;
  visit(()=>{faces++;});
  const vertices=new Float32Array(faces*4*stride),indices=new Uint32Array(faces*6);
  const shadows = interior ? null : canopyShadows(terrain);
  let face=0;
  visit((i,points,normal)=>{
    const base=4*face;
    const mineral=minerals[cover[i*4+1]] ?? minerals[0];
    const grass=normal[1]>0?(terrain.herbs?.[i] ?? 0):0;
    const sand=normal[1]>0 ? clamp((terrain.beach_sand?.[i] ?? 0)/0.25, 0, 1)*(1 - Math.min(1, grass*1.5)) : 0;
    let ground=mineral.map((v,k)=>v+([.33,.51,.22][k]-v)*grass);
    if (sand > 0) ground = ground.map((v,k)=>v+(sandColor[k]-v)*sand);
    const bloom = normal[1]>0 ? (terrain.flowers?.[i] ?? 0) : 0;
    if (bloom) ground = ground.map((v,k)=>v+([.93,.59,.75][k]-v)*bloom);
    const snow = normal[1] > 0.25 ? clamp((terrain.snow?.[i] ?? 0) / 0.6, 0, 1) : 0;
    if (snow > 0.04) ground = ground.map((v, k) => v + ([0.93, 0.96, 0.99][k] - v) * snow);
    if (shadows?.[i] && normal[1]>0) ground = ground.map(v=>v*(1-shadows[i]));
    const head=terrain.water?.[i]>0?(terrain.heads?.[i] ?? elevation[i]+terrain.water[i]):0;
    points.forEach(([x,y,z],j)=>{
      const start=(base+j)*stride;
      const wet=clamp((Math.max(0,head)-y)/9,0,.85);
      const color=ground.map((v,k)=>v+(waterColor[k]-v)*wet);
      vertices.set([x,y-centerY,z,...normal,...color],start);
    });
    indices.set([base,base+1,base+2,base,base+2,base+3],6*face++);
  });
  return {vertices,indices};
}

function terrainGeometry(terrain) {
  if (terrain.detail.size) return contactGeometry(terrain);
  const {width, height, pitch, elevation, water, cover, centerY} = terrain;
  // At regional pitch, cut-and-fill can live entirely in the parent columns.
  // Four independent roof corners also serve both sides of every vertical lip.
  const columns = terrain.graded;
  const corners = columns ? 4 : 1;
  let faces = (width-1)*(height-1);
  if (columns) {
    faces = elevation.length;
    for (let i=0; i<elevation.length; i++) {
      if (i%width+1<width && elevation[i]!==elevation[i+1]) faces++;
      if (i+width<elevation.length && elevation[i]!==elevation[i+width]) faces++;
    }
  }
  const vertices = new Float32Array(width * height * corners * stride);
  const indices = new Uint32Array(faces * 6);
  const shadows = canopyShadows(terrain);
  let index = 0;
  function quad(a,b,c,d) {
    indices[index++]=a; indices[index++]=b; indices[index++]=c;
    indices[index++]=a; indices[index++]=c; indices[index++]=d;
  }
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < width; col++) {
      const cell = row * width + col;
      let nx=0, ny=0, nz=0;
      if (!columns) {
        const west = Math.max(col - 1, 0), east = Math.min(col + 1, width - 1);
        const north = Math.max(row - 1, 0), south = Math.min(row + 1, height - 1);
        const dx = (elevation[row * width + east] - elevation[row * width + west]) / ((east - west) * pitch);
        const dz = (elevation[south * width + col] - elevation[north * width + col]) / ((south - north) * pitch);
        ny = 1 / Math.hypot(dx, 1, dz);
        nx = -dx * ny;
        nz = -dz * ny;
      }
      const mineral = minerals[cover[cell * 4 + 1]] ?? minerals[0];
      const herbs = terrain.herbs?.[cell] || 0;
      const sand = clamp((terrain.beach_sand?.[cell] ?? 0) / 0.25, 0, 1) * (1 - Math.min(1, herbs * 1.5));
      let ground = herbs ? mineral.map((value, k) => value + ([0.33,0.51,0.22][k] - value)*herbs) : mineral;
      if (sand > 0) ground = ground.map((v, k) => v + (sandColor[k] - v) * sand);
      const bloom = terrain.flowers?.[cell];
      if (bloom) ground = ground.map((v,k) => v + ([.93,.59,.75][k]-v)*bloom);
      const snow = clamp((terrain.snow?.[cell] ?? 0) / 0.6, 0, 1);
      if (snow > 0.04) ground = ground.map((v, k) => v + ([0.93, 0.96, 0.99][k] - v) * snow);
      if (shadows?.[cell]) ground = ground.map(v => v * (1-shadows[cell]));
      const depth = Math.max(water?.[cell] || 0, -elevation[cell]);
      const wet = clamp(depth / 9, 0, 0.85);
      const base = cell * corners;
      const x = (col - (width - 1) / 2) * pitch, z = (row - (height - 1) / 2) * pitch;
      for (let j=0; j<corners; j++) {
        const start = (base+j) * stride;
        vertices[start] = columns ? x + (j>=2 ? pitch/2 : -pitch/2) : x;
        vertices[start+1] = elevation[cell] - centerY;
        vertices[start+2] = columns ? z + (j===1 || j===2 ? pitch/2 : -pitch/2) : z;
        vertices[start+3] = nx;
        vertices[start+4] = ny;
        vertices[start+5] = nz;
        for (let k=0; k<3; k++) vertices[start+6+k] = ground[k]*(1-wet) + waterColor[k]*wet;
      }
      if (columns) {
        quad(base, base+1, base+2, base+3);
        if (col+1<width && elevation[cell]!==elevation[cell+1])
          quad(base+3, base+2, base+5, base+4);
        if (row+1<height && elevation[cell]!==elevation[cell+width]) {
          const south = base+4*width;
          quad(base+2, base+1, south, south+3);
        }
      } else if (col+1<width && row+1<height) {
        // Preserve the NE/SW diagonal used by settlement ground sampling.
        quad(cell+1, cell, cell+width, cell+width+1);
      }
    }
  }
  return {vertices, indices};
}

// A cave side is visible only alongside the solid part of the neighbouring column.
function caveFaces(terrain, face) {
  const {width, height, pitch, elevation, caves, centerY} = terrain;
  const half = pitch / 2;
  for (const [cell, intervals] of caves) {
    const col = cell % width;
    const row = Math.floor(cell / width);
    const x = (col - (width - 1) / 2) * pitch;
    const z = (row - (height - 1) / 2) * pitch;
    const corners = [
      [x - half, z - half], [x + half, z - half],
      [x + half, z + half], [x - half, z + half],
    ];
    const neighbours = [
      row > 0 ? cell - width : -1,
      col < width - 1 ? cell + 1 : -1,
      row < height - 1 ? cell + width : -1,
      col > 0 ? cell - 1 : -1,
    ];
    const sideNormals = [[0, 0, 1], [-1, 0, 0], [0, 0, -1], [1, 0, 0]];
    for (const [bottom, ceiling] of intervals) {
      face(corners.map(([cx, cz]) => [cx, bottom - centerY, cz]), [0, 1, 0]);
      if (ceiling < elevation[cell]) {
        face(corners.map(([cx, cz]) => [cx, ceiling - centerY, cz]), [0, -1, 0]);
      }
      for (let side = 0; side < neighbours.length; side++) {
        const neighbour = neighbours[side];
        if (neighbour < 0) continue;
        const top = Math.min(ceiling, elevation[neighbour]);
        let floor = bottom;
        const [ax, az] = corners[side];
        const [bx, bz] = corners[(side + 1) % corners.length];
        const wall = (lo, hi) => face([
          [ax, lo - centerY, az], [bx, lo - centerY, bz],
          [bx, hi - centerY, bz], [ax, hi - centerY, az],
        ], sideNormals[side]);
        for (const [gapBottom, gapTop] of caves.get(neighbour) ?? []) {
          if (gapBottom >= top) break;
          if (gapBottom > floor) wall(floor, gapBottom);
          floor = Math.max(floor, gapTop);
        }
        if (top > floor) wall(floor, top);
      }
    }
  }
}

function caveGeometry(terrain) {
  if (terrain.detail.size) return contactGeometry(terrain,true);
  let faces = 0;
  caveFaces(terrain, () => { faces++; });
  const vertices = new Float32Array(faces * verticesPerFace * stride);
  const indices = new Uint32Array(faces * 6);
  let vertex = 0;
  let index = 0;
  caveFaces(terrain, (corners, normal) => {
    indices.set([vertex, vertex + 1, vertex + 2, vertex, vertex + 2, vertex + 3], index);
    index += 6;
    for (const point of corners) {
      const start = vertex * stride;
      vertices.set(point, start);
      vertices.set(normal, start + 3);
      vertices.set(caveColor, start + 6);
      vertex++;
    }
  });
  return {vertices, indices};
}

// A surface raster cannot locate two pools at different heights below one pixel.
function wetGeometry(terrain, interior) {
  const mesh = interior ? caveGeometry(terrain) : terrainGeometry(terrain);
  const {pools, width, height, pitch, centerY} = terrain;
  const include = n => pools[n+7] === Number(!interior) && pools[n+6] > pools[n+5]
    && pools[n+3] > pools[n+1] && pools[n+4] > pools[n+2];
  let count = 0;
  for (let n=0; n<pools.length; n+=8) if (include(n)) count++;
  if (!count) return mesh;
  const vertices = new Float32Array(mesh.vertices.length + 4*stride*count);
  const indices = new Uint32Array(mesh.indices.length + 6*count);
  vertices.set(mesh.vertices);
  indices.set(mesh.indices);
  let base = mesh.vertices.length/stride, index = mesh.indices.length;
  for (let n=0; n<pools.length; n+=8) {
    if (!include(n)) continue;
    const [cell, x0, z0, x1, z1, , head] = pools.subarray(n,n+8);
    const ox = (cell%width-width/2)*pitch, oz = (Math.floor(cell/width)-height/2)*pitch;
    indices.set([base,base+1,base+2,base,base+2,base+3],index);
    index+=6;
    for (const [x,z] of [[x0,z0],[x0,z1],[x1,z1],[x1,z0]]) {
      vertices.set([ox+x,head-centerY,oz+z,0,1,0,...waterColor],base++*stride);
    }
  }
  return {vertices,indices};
}

const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
function unit(vector) {
  const length = Math.hypot(...vector);
  return vector.map(component => component / length);
}

function cameraAxes(offset) {
  const forward = unit(offset);
  const right = unit(cross([0, 1, 0], forward));
  const up = cross(forward, right);
  return {forward, right, up};
}

function viewMatrix(offset, target) {
  const {forward, right, up} = cameraAxes(offset);
  const eye = offset.map((axis, i) => axis + target[i]);
  return new Float32Array([
    right[0], up[0], forward[0], 0,
    right[1], up[1], forward[1], 0,
    right[2], up[2], forward[2], 0,
    -dot(right, eye), -dot(up, eye), -dot(forward, eye), 1,
  ]);
}

function openWaterGeometry(terrain) {
  const { width, height, pitch, elevation, water, heads, seaLevel, centerY } = terrain;
  if (!elevation) return null;
  let count = 0;
  for (let i = 0; i < elevation.length; i++) {
    const seaDepth = seaLevel !== null && elevation[i] < seaLevel ? seaLevel - elevation[i] : 0;
    const d = Math.max(water?.[i] ?? 0, seaDepth);
    if (d > 0.03) count++;
  }
  if (!count) return null;
  const vertices = new Float32Array(count * 4 * stride);
  const indices = new Uint32Array(count * 6);
  const half = pitch * 0.5;
  let face = 0;
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < width; col++) {
      const i = row * width + col;
      const seaDepth = seaLevel !== null && elevation[i] < seaLevel ? seaLevel - elevation[i] : 0;
      const d = Math.max(water?.[i] ?? 0, seaDepth);
      if (d <= 0.03) continue;
      const x = (col - (width - 1) * 0.5) * pitch;
      const z = (row - (height - 1) * 0.5) * pitch;
      const surf = heads?.[i] ?? Math.max(seaLevel ?? -Infinity, elevation[i] + (water?.[i] || 0));
      const y = surf - centerY + 0.04;
      const depthCue = clamp(d / 10, 0, 1);
      const base = face * 4;
      for (const [k, [dx, dz]] of [[0, [-half, -half]], [1, [-half, half]], [2, [half, half]], [3, [half, -half]]]) {
        vertices.set([x + dx, y, z + dz, 0, 1, 0, depthCue, 0.42, 0.52], (base + k) * stride);
      }
      indices.set([base, base + 1, base + 2, base, base + 2, base + 3], face * 6);
      face++;
    }
  }
  return { vertices, indices };
}

function orthoMatrix(halfExtent, near, far) {
  const r = 1 / Math.max(1, halfExtent);
  const nf = 1 / (near - far);
  return new Float32Array([
    r, 0, 0, 0,
    0, r, 0, 0,
    0, 0, 2 * nf, 0,
    0, 0, (far + near) * nf, 1,
  ]);
}

function mulMat4Local(a, b) {
  const out = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      out[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
    }
  }
  return out;
}

function projection(aspect, near, far) {
  const focal = 1 / Math.tan(Math.PI / 8);
  const inverse = 1 / (near - far);
  return new Float32Array([
    focal / aspect, 0, 0, 0, 0, focal, 0, 0,
    0, 0, (near + far) * inverse, -1, 0, 0, 2 * near * far * inverse, 0,
  ]);
}

function shader(gl, type, source) {
  const object = gl.createShader(type);
  gl.shaderSource(object, source);
  gl.compileShader(object);
  if (!gl.getShaderParameter(object, gl.COMPILE_STATUS)) {
    const error = gl.getShaderInfoLog(object);
    gl.deleteShader(object);
    throw new Error(error);
  }
  return object;
}

function linkProgram(gl, vsSrc, fsSrc) {
  const vertex = shader(gl, gl.VERTEX_SHADER, vsSrc);
  const fragment = shader(gl, gl.FRAGMENT_SHADER, fsSrc);
  const object = gl.createProgram();
  gl.attachShader(object, vertex);
  gl.attachShader(object, fragment);
  gl.linkProgram(object);
  gl.deleteShader(vertex);
  gl.deleteShader(fragment);
  if (!gl.getProgramParameter(object, gl.LINK_STATUS)) {
    const error = gl.getProgramInfoLog(object);
    gl.deleteProgram(object);
    throw new Error(error);
  }
  return object;
}

function skyProgram(gl) {
  return linkProgram(
    gl,
    `#version 300 es
    out vec2 vUv;
    void main() {
      vec2 pos = vec2((gl_VertexID & 1) == 0 ? -1.0 : 1.0, (gl_VertexID & 2) == 0 ? -1.0 : 1.0);
      vUv = pos * 0.5 + 0.5;
      gl_Position = vec4(pos, 0.9999, 1.0);
    }`,
    `#version 300 es
    precision mediump float;
    in vec2 vUv;
    uniform float cameraTilt;
    out vec4 color;
    void main() {
      float h = clamp(vUv.y + (0.45 - cameraTilt) * 0.25, 0.0, 1.0);
      vec3 zenith = vec3(0.55, 0.71, 0.84);
      vec3 horizon = vec3(0.87, 0.89, 0.85);
      vec3 ground = vec3(0.76, 0.77, 0.72);
      vec3 sky = h < 0.35 ? mix(ground, horizon, h / 0.35) : mix(horizon, zenith, pow((h - 0.35) / 0.65, 0.75));
      color = vec4(sky, 1.0);
    }`,
  );
}

function shadowProgram(gl) {
  return linkProgram(
    gl,
    `#version 300 es
    layout(location = 0) in vec3 position;
    layout(location = 3) in vec4 baseAndAngle;
    layout(location = 4) in vec2 radiusAndHeight;
    uniform bool plant;
    uniform float shiftY;
    uniform mat4 lightVP;
    void main() {
      vec3 point = position;
      point.y += shiftY;
      if (plant) {
        vec3 scale = radiusAndHeight.xyx;
        float c = cos(baseAndAngle.w), s = sin(baseAndAngle.w);
        mat2 turn = mat2(c, -s, s, c);
        point *= scale;
        point.xz = turn * point.xz;
        point += baseAndAngle.xyz;
      }
      gl_Position = lightVP * vec4(point, 1.0);
    }`,
    `#version 300 es
    precision mediump float;
    void main() {}`,
  );
}

function program(gl) {
  return linkProgram(
    gl,
    `#version 300 es
    layout(location = 0) in vec3 position;
    layout(location = 1) in vec3 normal;
    layout(location = 2) in vec3 material;
    layout(location = 3) in vec4 baseAndAngle;
    layout(location = 4) in vec2 radiusAndHeight;
    uniform bool plant;
    uniform float shiftY;
    uniform mat4 view;
    uniform mat4 projection;
    uniform mat4 lightVP;
    out vec3 shade;
    out vec3 pixelNormal;
    out vec3 localPoint;
    out vec4 shadowCoord;
    void main() {
      shade = material;
      vec3 point = position;
      point.y += shiftY;
      pixelNormal = normal;
      if (plant) {
        vec3 scale = radiusAndHeight.xyx;
        float c = cos(baseAndAngle.w), s = sin(baseAndAngle.w);
        mat2 turn = mat2(c, -s, s, c);
        point *= scale;
        point.xz = turn * point.xz;
        point += baseAndAngle.xyz;
        pixelNormal = normal / scale;
        pixelNormal.xz = turn * pixelNormal.xz;
      }
      vec4 world = vec4(point, 1.0);
      gl_Position = projection * view * world;
      shadowCoord = lightVP * world;
      localPoint = point;
    }`,
    `#version 300 es
    precision highp float;
    uniform float opacity;
    uniform bool hasShadow;
    uniform bool waterPass;
    uniform bool flatPass;
    uniform float fogDensity;
    uniform vec3 cameraPos;
    uniform sampler2D shadowMap;
    in vec3 shade;
    in vec3 pixelNormal;
    in vec3 localPoint;
    in vec4 shadowCoord;
    uniform vec4 caveCut;
    uniform vec3 cutView;
    uniform float clipZ;
    out vec4 color;

    float sampleShadow(vec4 sc, vec3 n, vec3 sun) {
      if (!hasShadow) return 1.0;
      vec3 proj = sc.xyz / sc.w * 0.5 + 0.5;
      if (proj.x < 0.0 || proj.x > 1.0 || proj.y < 0.0 || proj.y > 1.0 || proj.z > 1.0) return 1.0;
      float bias = max(0.0012 * (1.0 - max(0.0, dot(n, sun))), 0.00045);
      float lit = 0.0;
      vec2 texel = 1.0 / vec2(${SHADOW_SIZE}.0);
      for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
          float depth = texture(shadowMap, proj.xy + vec2(float(x), float(y)) * texel).r;
          lit += (proj.z - bias <= depth) ? 1.0 : 0.22;
        }
      }
      return lit / 9.0;
    }

    vec3 aces(vec3 x) {
      return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
    }

    void main() {
      if (!flatPass && localPoint.z > clipZ) discard;
      if (flatPass) {
        color = vec4(shade, opacity);
        return;
      }
      if (caveCut.w > 0.0 && distance(localPoint.xz, caveCut.xz) < caveCut.w) {
        bool nearWall = dot(localPoint.xz - caveCut.xz, cutView.xz) > 0.25;
        if (localPoint.y > caveCut.y + (nearWall ? 0.16 : cutView.y)) discard;
      }
      vec3 sun = normalize(vec3(0.42, 0.82, -0.39));
      vec3 normal = pixelNormal;
      if (dot(normal, normal) == 0.0) {
        normal = cross(dFdx(localPoint), dFdy(localPoint));
        if (!gl_FrontFacing) normal = -normal;
      }
      normal = normalize(normal);
      vec3 viewDir = normalize(cameraPos - localPoint);

      if (waterPass) {
        float fresnel = 0.04 + 0.96 * pow(clamp(1.0 - max(0.0, dot(viewDir, vec3(0.0, 1.0, 0.0))), 0.0, 1.0), 4.2);
        vec3 halfVec = normalize(sun + viewDir);
        float spec = pow(max(0.0, dot(normal, halfVec)), 96.0) * 0.85;
        vec3 shallow = vec3(0.18, 0.52, 0.54);
        vec3 deep = vec3(0.06, 0.23, 0.34);
        vec3 skyRefl = vec3(0.68, 0.81, 0.90);
        vec3 baseWater = mix(shallow, deep, clamp(shade.r, 0.0, 1.0));
        vec3 litWater = mix(baseWater, skyRefl, fresnel) + vec3(1.0, 0.97, 0.88) * spec;
        float dist = length(cameraPos - localPoint);
        float fog = 1.0 - exp(-dist * fogDensity);
        vec3 mapped = pow(aces(mix(litWater, vec3(0.84, 0.87, 0.83), clamp(fog * 0.75, 0.0, 0.85))), vec3(1.0 / 2.2));
        color = vec4(mapped, mix(0.62, 0.92, clamp(shade.r * 0.7 + fresnel * 0.5, 0.0, 1.0)));
        return;
      }

      vec3 albedo = pow(clamp(shade, 0.0, 1.0), vec3(2.2));
      float ndl = max(0.0, dot(normal, sun));
      float shadow = sampleShadow(shadowCoord, normal, sun);
      vec3 hemiSky = vec3(0.36, 0.45, 0.56);
      vec3 hemiGround = vec3(0.24, 0.21, 0.17);
      vec3 ambient = mix(hemiGround, hemiSky, normal.y * 0.5 + 0.5) * (0.78 + 0.22 * clamp(normal.y, 0.0, 1.0));
      vec3 direct = vec3(1.22, 1.15, 1.04) * ndl * shadow;
      vec3 lit = albedo * (ambient + direct);
      float dist = length(cameraPos - localPoint);
      float fog = clamp(1.0 - exp(-dist * fogDensity), 0.0, 0.82);
      vec3 skyFog = pow(vec3(0.85, 0.88, 0.84), vec3(2.2));
      vec3 finalLinear = mix(lit, skyFog, fog * 0.75);
      color = vec4(pow(aces(finalLinear), vec3(1.0 / 2.2)), opacity);
    }`,
  );
}

function upload(gl, {vertices, indices}) {
  const layout = gl.createVertexArray();
  const points = gl.createBuffer();
  const triangles = indices ? gl.createBuffer() : null;
  gl.bindVertexArray(layout);
  gl.bindBuffer(gl.ARRAY_BUFFER, points);
  gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
  for (let attribute = 0; attribute < 3; attribute++) {
    gl.enableVertexAttribArray(attribute);
    gl.vertexAttribPointer(attribute, 3, gl.FLOAT, false, stride * 4, attribute * 12);
  }
  if (triangles) {
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, triangles);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
  }
  gl.bindVertexArray(null);
  const count = indices ? indices.length : vertices.length/stride;
  return {
    draw() {
      gl.bindVertexArray(layout);
      if (indices) gl.drawElements(gl.TRIANGLES, count, gl.UNSIGNED_INT, 0);
      else gl.drawArrays(gl.TRIANGLES,0,count);
    },
    destroy() {
      gl.deleteVertexArray(layout);
      gl.deleteBuffer(points);
      if (triangles) gl.deleteBuffer(triangles);
    },
  };
}

function fruitMesh(template,profile) {
  const mesh=template.slice(), tau=2*Math.PI;
  for(let i=0;i<mesh.length;i+=9) {
    const t=((Math.atan2(mesh[i+2],mesh[i])+tau)%tau)*profile.length/tau;
    const k=Math.floor(t)%profile.length;
    const radius=profile[k]+(t-Math.floor(t))*(profile[(k+1)%profile.length]-profile[k]);
    mesh[i]*=radius;
    mesh[i+2]*=radius;
  }
  for(let i=0;i<mesh.length;i+=27) {
    const ab=[0,1,2].map(k=>mesh[i+9+k]-mesh[i+k]);
    const ac=[0,1,2].map(k=>mesh[i+18+k]-mesh[i+k]);
    const n=cross(ab,ac), len=Math.hypot(...n);
    if(len>0) for(let j=0;j<3;j++) mesh.set(n.map(v=>v/len),i+9*j+3);
  }
  return mesh;
}

function plantBatches(gl, terrain, shapes) {
  const groups = new Map();
  for (const plant of terrain.plants) {
    let key = plant.joints ? (plant.id ? "tree-"+plant.id : "tree-cell-" + plant.cell) : plant.species + plant.variant + "-" + plant.stage
      + (plant.form && plant.form !== "natural" ? "-" + plant.form : "");
    if (plant.cap_profile?.length) {
      const fruit="fruit-"+plant.cell+"-"+plant.id;
      shapes[fruit] ??= fruitMesh(shapes[key],plant.cap_profile);
      key=fruit;
    }
    if (!groups.has(key)) groups.set(key, []);
    const col = plant.cell % terrain.width + (plant.offset_m?.[0] ?? 0)/terrain.pitch, row = Math.floor(plant.cell / terrain.width) + (plant.offset_m?.[1] ?? 0)/terrain.pitch;
    groups.get(key).push((col - (terrain.width-1)/2) * terrain.pitch,
      (plant.ground_m ?? terrain.elevation[plant.cell]) - terrain.centerY, (row - (terrain.height-1)/2) * terrain.pitch,
      plant.bearing * Math.PI / 180, plant.radius, plant.height);
  }
  return Array.from(groups, ([key, instances]) => {
    const vertices = shapes[key];
    const layout = gl.createVertexArray();
    gl.bindVertexArray(layout);
    const mesh = gl.createBuffer(), placements = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, mesh);
    gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
    for (let attr = 0; attr < 3; attr++) {
      gl.enableVertexAttribArray(attr);
      gl.vertexAttribPointer(attr, 3, gl.FLOAT, false, 36, attr*12);
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, placements);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(instances), gl.STATIC_DRAW);
    for (const [attribute, size, offset] of [[3,4,0],[4,2,16]]) {
      gl.enableVertexAttribArray(attribute);
      gl.vertexAttribPointer(attribute, size, gl.FLOAT, false, 24, offset);
      gl.vertexAttribDivisor(attribute, 1);
    }
    gl.bindVertexArray(null);
    return {
      draw() {
        gl.bindVertexArray(layout);
        gl.drawArraysInstanced(gl.TRIANGLES, 0, vertices.length / stride, instances.length / 6);
      },
      destroy() {
        gl.deleteVertexArray(layout);
        gl.deleteBuffer(mesh);
        gl.deleteBuffer(placements);
      }
    };
  });
}

export function createTerrainViewport(canvas) {
  const gl = canvas.getContext("webgl2", {alpha: false, antialias: true});
  if (!gl) throw new Error("La vue orbitale nécessite WebGL 2.");
  const listeners = new AbortController();
  let source;
  let terrain;
  let ground;
  let voids;
  let surface;
  let openWater;
  let gizmoMesh;
  let gizmoState = null;
  let clipFraction = 1.0;
  let flora = [], shapes = {};
  let shaderProgram, skyProg, shadowProg;
  let shadowFbo, shadowTex, shadowReady = false;
  let skyVao;
  let uniforms, skyUniforms, shadowUniforms;
  let lastView = null, lastProj = null;
  let frame = 0;
  let yaw = startYaw;
  let tilt = startPitch;
  let zoom = 1;
  let target = [0, 0, 0];
  let mode = "surface";
  let drag = null;
  let destroyed = false;
  const touchAction = canvas.style.touchAction;

  function buildGizmo() {
    if (!gizmoState?.active || !terrain?.elevation) {
      gizmoMesh?.destroy();
      gizmoMesh = null;
      return;
    }
    const segs = 48;
    const hasBearing = Number.isFinite(gizmoState.bearing);
    const lines = segs + (hasBearing ? 1 : 0);
    const vertices = new Float32Array(lines * 2 * stride);
    const lx0 = (gizmoState.worldX - terrain.worldCenter[0]) / terrain.unit;
    const lz0 = (gizmoState.worldZ - terrain.worldCenter[2]) / terrain.unit;
    const r = gizmoState.radius / terrain.unit;
    const pad = Math.max(0.4, terrain.pitch * 0.15);
    const ptAt = (lx, lz, color) => [
      lx, (sampleElevation(terrain, lx, lz) ?? 0) + pad, lz, 0, 1, 0, ...color,
    ];
    for (let k = 0; k < segs; k++) {
      const a0 = (2 * Math.PI * k) / segs;
      const a1 = (2 * Math.PI * (k + 1)) / segs;
      const p0 = ptAt(lx0 + Math.cos(a0) * r, lz0 + Math.sin(a0) * r, [0.98, 0.72, 0.18]);
      const p1 = ptAt(lx0 + Math.cos(a1) * r, lz0 + Math.sin(a1) * r, [0.98, 0.72, 0.18]);
      vertices.set(p0, (k * 2) * stride);
      vertices.set(p1, (k * 2 + 1) * stride);
    }
    if (hasBearing) {
      const rad = (gizmoState.bearing * Math.PI) / 180;
      const tx = lx0 + Math.sin(rad) * r;
      const tz = lz0 - Math.cos(rad) * r;
      vertices.set(ptAt(lx0, lz0, [0.95, 0.97, 0.42]), (segs * 2) * stride);
      vertices.set(ptAt(tx, tz, [0.95, 0.97, 0.42]), (segs * 2 + 1) * stride);
    }
    gizmoMesh?.destroy();
    const layout = gl.createVertexArray();
    const buf = gl.createBuffer();
    gl.bindVertexArray(layout);
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
    for (let attr = 0; attr < 3; attr++) {
      gl.enableVertexAttribArray(attr);
      gl.vertexAttribPointer(attr, 3, gl.FLOAT, false, stride * 4, attr * 12);
    }
    gl.bindVertexArray(null);
    gizmoMesh = {
      draw() { gl.bindVertexArray(layout); gl.drawArrays(gl.LINES, 0, lines * 2); },
      destroy() { gl.deleteVertexArray(layout); gl.deleteBuffer(buf); },
    };
  }

  function initialize() {
    shaderProgram = program(gl);
    skyProg = skyProgram(gl);
    shadowProg = shadowProgram(gl);
    skyVao = gl.createVertexArray();
    uniforms = Object.fromEntries(
      ["view", "projection", "lightVP", "shadowMap", "hasShadow", "waterPass", "flatPass",
        "fogDensity", "cameraPos", "opacity", "plant", "shiftY", "caveCut", "cutView", "clipZ"]
        .map(name => [name, gl.getUniformLocation(shaderProgram, name)]),
    );
    skyUniforms = { cameraTilt: gl.getUniformLocation(skyProg, "cameraTilt") };
    shadowUniforms = Object.fromEntries(
      ["plant", "shiftY", "lightVP"].map(name => [name, gl.getUniformLocation(shadowProg, name)]),
    );

    shadowTex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, shadowTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.DEPTH_COMPONENT24, SHADOW_SIZE, SHADOW_SIZE, 0, gl.DEPTH_COMPONENT, gl.UNSIGNED_INT, null);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    shadowFbo = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, shadowFbo);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, shadowTex, 0);
    gl.drawBuffers([gl.NONE]);
    gl.readBuffer(gl.NONE);
    shadowReady = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, null);

    gl.enable(gl.DEPTH_TEST);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0.085, 0.10, 0.125, 1);
  }

  function cameraOffset(aspect) {
    const distance = terrain.radius * 2.45 * zoom / Math.min(aspect, 1);
    return [
      distance * Math.sin(yaw) * Math.cos(tilt),
      distance * Math.sin(tilt),
      distance * Math.cos(yaw) * Math.cos(tilt),
    ];
  }

  function render() {
    frame = 0;
    if (gl.isContextLost()) return;
    const {clientWidth, clientHeight} = canvas;
    if (!clientWidth || !clientHeight) return;
    const density = Math.min(devicePixelRatio || 1, 2);
    const width = Math.round(clientWidth * density);
    const height = Math.round(clientHeight * density);
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    const lightTheme = typeof document !== "undefined" && document.documentElement?.dataset?.theme === "light";
    if (lightTheme) gl.clearColor(0.86, 0.88, 0.84, 1);
    else gl.clearColor(0.085, 0.10, 0.125, 1);
    if (!ground) {
      gl.viewport(0, 0, width, height);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      return;
    }
    const aspect = width / height;
    const offset = cameraOffset(aspect);
    const distance = Math.hypot(...offset);
    const eye = offset.map((v, i) => v + target[i]);
    const viewMat = viewMatrix(offset, target);
    const projMat = projection(aspect, Math.max(0.05, distance / 1024), distance + terrain.radius * 5);
    lastView = viewMat;
    lastProj = projMat;

    const sunDir = unit([0.42, 0.82, -0.39]);
    const lightDist = Math.max(60, terrain.radius * 2.1);
    const lView = viewMatrix(sunDir.map(v => v * lightDist), [0, 0, 0]);
    const lProj = orthoMatrix(Math.max(32, terrain.radius * 1.18), 0.5, lightDist * 2.4);
    const lightVP = mulMat4Local(lProj, lView);

    const drawShadowPass = shadowReady && mode !== "caves";
    if (drawShadowPass) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, shadowFbo);
      gl.viewport(0, 0, SHADOW_SIZE, SHADOW_SIZE);
      gl.clear(gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.DEPTH_TEST);
      gl.depthMask(true);
      gl.useProgram(shadowProg);
      gl.uniformMatrix4fv(shadowUniforms.lightVP, false, lightVP);
      gl.uniform1i(shadowUniforms.plant, 0);
      gl.uniform1f(shadowUniforms.shiftY, 0);
      if (surface) {
        gl.uniform1f(shadowUniforms.shiftY, -terrain.centerY);
        surface.draw();
        gl.uniform1f(shadowUniforms.shiftY, 0);
      }
      ground.draw();
      gl.uniform1i(shadowUniforms.plant, 1);
      for (const batch of flora) batch.draw();
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    }

    gl.viewport(0, 0, width, height);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    gl.disable(gl.DEPTH_TEST);
    gl.depthMask(false);
    gl.useProgram(skyProg);
    gl.uniform1f(skyUniforms.cameraTilt, tilt);
    gl.bindVertexArray(skyVao);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    gl.enable(gl.DEPTH_TEST);
    gl.depthMask(true);

    gl.useProgram(shaderProgram);
    gl.uniformMatrix4fv(uniforms.view, false, viewMat);
    gl.uniformMatrix4fv(uniforms.projection, false, projMat);
    gl.uniformMatrix4fv(uniforms.lightVP, false, lightVP);
    gl.uniform3fv(uniforms.cameraPos, eye);
    gl.uniform1f(uniforms.fogDensity, 0.28 / Math.max(120, terrain.radius * 2.5));
    gl.uniform1i(uniforms.hasShadow, drawShadowPass ? 1 : 0);
    gl.uniform1i(uniforms.waterPass, 0);
    gl.uniform1i(uniforms.flatPass, 0);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, shadowTex);
    gl.uniform1i(uniforms.shadowMap, 0);
    gl.uniform1i(uniforms.plant, 0);
    gl.uniform4f(uniforms.caveCut, 0, 0, 0, 0);
    const clipWorldZ = clipFraction >= 0.99 || !terrain?.height ? 1e9 : clipFraction * terrain.height * terrain.pitch * 0.52;
    gl.uniform1f(uniforms.clipZ, clipWorldZ);
    gl.uniform1f(uniforms.opacity, 1);
    if (surface) {
      gl.uniform1f(uniforms.shiftY, -terrain.centerY);
      surface.draw();
      gl.uniform1f(uniforms.shiftY, 0);
    }
    if (mode === "caves" && (terrain.hasCaves || terrain.plants?.some(p => p.joints))) {
      gl.uniform1f(uniforms.opacity, 1);
      for (const refuge of terrain.refuges ?? []) {
        const x = refuge.x - terrain.worldCenter[0], z = refuge.z - terrain.worldCenter[2];
        const y = refuge.base_m - terrain.centerY;
        const radius = Math.max(refuge.length_m * 2.1, refuge.width_m * 2.1, refuge.height_m * 5.2);
        if (Math.hypot(target[0] - x, target[2] - z) < radius && Math.abs(target[1] - y) < refuge.height_m + 1) {
          gl.uniform4f(uniforms.caveCut, x, y, z, radius);
          gl.uniform3f(uniforms.cutView, Math.sin(yaw), refuge.height_m * 0.76, Math.cos(yaw));
          break;
        }
      }
      if (terrain.hasCaves) {
        voids ??= upload(gl, wetGeometry(terrain, true));
        voids.draw();
      }
      gl.uniform1i(uniforms.plant, 1);
      for (const batch of flora) batch.draw();
      gl.uniform1i(uniforms.plant, 0);
      gl.enable(gl.BLEND);
      gl.depthMask(false);
      gl.uniform1f(uniforms.opacity, 0.27);
      ground.draw();
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    } else {
      gl.uniform1f(uniforms.opacity, 1);
      ground.draw();
      gl.uniform1i(uniforms.plant, 1);
      for (const batch of flora) batch.draw();
      gl.uniform1i(uniforms.plant, 0);
      if (openWater) {
        gl.enable(gl.BLEND);
        gl.depthMask(false);
        gl.uniform1i(uniforms.waterPass, 1);
        openWater.draw();
        gl.uniform1i(uniforms.waterPass, 0);
        gl.depthMask(true);
        gl.disable(gl.BLEND);
      }
    }
    if (gizmoMesh) {
      gl.uniform1i(uniforms.flatPass, 1);
      gl.uniform1f(uniforms.opacity, 0.95);
      gizmoMesh.draw();
      gl.uniform1i(uniforms.flatPass, 0);
    }
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.bindVertexArray(null);
  }

  function resize() {
    if (!frame && !destroyed) frame = requestAnimationFrame(render);
  }
  function reset() {
    yaw = startYaw;
    tilt = startPitch;
    zoom = 1;
    target = [0, 0, 0];
    resize();
  }
  function orbit(dx, dy) {
    yaw += dx;
    tilt = clamp(tilt + dy, -1.45, 1.45);
    resize();
  }
  function camera() {
    if (!terrain) return null;
    const aspect = canvas.clientWidth / canvas.clientHeight || 1;
    return {
      target: target.map((v,k) => terrain.worldCenter[k] + v*terrain.unit),
      distance: terrain.radius*2.45*zoom*terrain.unit / Math.min(aspect,1), yaw, tilt,
    };
  }
  function restoreCamera(pose) {
    if (!terrain || !pose) return;
    target = pose.target.map((v,k) => (v-terrain.worldCenter[k])/terrain.unit);
    const aspect = canvas.clientWidth / canvas.clientHeight || 1;
    zoom = pose.distance*Math.min(aspect,1)/(terrain.radius*2.45*terrain.unit);
    yaw = pose.yaw; tilt = pose.tilt;
    resize();
  }
  function changeZoom(delta) {
    if (!terrain) return;
    const minZoom = Math.min(0.11, 2 * (terrain.pitch ?? 1) / terrain.radius);
    zoom = clamp(zoom * Math.exp(delta), minZoom, 5);
    resize();
  }
  function pan(dx, dy) {
    if (!terrain || !canvas.clientHeight) return;
    const offset = cameraOffset(canvas.clientWidth / canvas.clientHeight);
    const {right, up} = cameraAxes(offset);
    const step = 2 * Math.hypot(...offset) * Math.tan(Math.PI / 8) / canvas.clientHeight;
    target = target.map((value, i) => clamp(
      value + step * (-right[i] * dx + up[i] * dy), -terrain.radius, terrain.radius,
    ));
    resize();
  }
  function on(event, handler, options) {
    canvas.addEventListener(event, handler, {...options, signal: listeners.signal});
  }

  initialize();
  canvas.style.touchAction = "none";
  const observer = new ResizeObserver(resize);
  observer.observe(canvas);
  function fly(forwardStep, rightStep, upStep) {
    if (!terrain) return;
    const stepSize = Math.max(terrain.pitch * 1.5, terrain.radius * 0.05 * zoom);
    const fx = -Math.sin(yaw), fz = -Math.cos(yaw);
    const rx = Math.cos(yaw), rz = -Math.sin(yaw);
    target = [
      clamp(target[0] + (fx * forwardStep + rx * rightStep) * stepSize, -terrain.radius, terrain.radius),
      clamp(target[1] + upStep * stepSize * 0.6, -terrain.radius, terrain.radius),
      clamp(target[2] + (fz * forwardStep + rz * rightStep) * stepSize, -terrain.radius, terrain.radius),
    ];
    resize();
  }
  on("webglcontextlost", event => event.preventDefault());
  on("webglcontextrestored", () => {
    initialize();
    ground = terrain ? upload(gl, terrain.voxels || wetGeometry(terrain, false)) : null;
    const ow = terrain && !terrain.voxels ? openWaterGeometry(terrain) : null;
    openWater = ow ? upload(gl, ow) : null;
    surface = terrain?.surface ? upload(gl,terrain.surface) : null;
    flora = terrain && !terrain.voxels ? plantBatches(gl, terrain, shapes) : [];
    buildGizmo();
    voids = null;
    resize();
  });
  on("pointerdown", event => {
    if (drag || (event.button !== 0 && event.button !== 1)) return;
    if (event.button === 1) event.preventDefault();
    canvas.setPointerCapture(event.pointerId);
    drag = {id: event.pointerId, x: event.clientX, y: event.clientY, pan: event.button === 1};
  });
  on("pointermove", event => {
    if (drag?.id !== event.pointerId) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    if (drag.pan || event.shiftKey) pan(dx, dy);
    else orbit(-dx * 0.008, dy * 0.008);
    drag.x = event.clientX;
    drag.y = event.clientY;
  });
  on("lostpointercapture", event => {
    if (drag?.id === event.pointerId) drag = null;
  });
  on("wheel", event => {
    event.preventDefault();
    const step = event.deltaMode === 1 ? 18 : event.deltaMode === 2 ? canvas.clientHeight : 1;
    changeZoom(clamp(event.deltaY * step, -300, 300) * 0.0025);
  }, {passive: false});
  on("dblclick", reset);
  on("keydown", event => {
    switch (event.key) {
      case "ArrowLeft": orbit(-0.15, 0); break;
      case "ArrowRight": orbit(0.15, 0); break;
      case "ArrowUp": orbit(0, 0.15); break;
      case "ArrowDown": orbit(0, -0.15); break;
      case "w": case "W": fly(1, 0, 0); break;
      case "s": case "S": fly(-1, 0, 0); break;
      case "a": case "A": fly(0, -1, 0); break;
      case "d": case "D": fly(0, 1, 0); break;
      case "e": case "E": fly(0, 0, 1); break;
      case "q": case "Q": fly(0, 0, -1); break;
      case "+": case "=": changeZoom(-0.2); break;
      case "-": changeZoom(0.2); break;
      case "Home": reset(); break;
      default: return;
    }
    event.preventDefault();
  });
  resize();
  return {
    setVoxelTile(data,size,window) {
      const domain=JSON.stringify(window);
      const geometry=voxelGeometry(data,size);
      const next=gl.isContextLost() ? null : upload(gl,geometry);
      const changed=terrain?.domain!==domain;
      ground?.destroy(); voids?.destroy(); openWater?.destroy(); openWater = null;
      gizmoMesh?.destroy(); gizmoMesh = null;
      surface?.destroy(); surface=null;
      for (const batch of flora) batch.destroy();
      ground=next; voids=null; flora=[]; source=null; mode="surface";
      terrain={voxels:geometry,radius:Math.hypot(...size)/2,domain,caves:new Map(),unit:window.pitch,
        worldCenter:window.origin.map((v,k) => v+(size[k]-1)*window.pitch/2)};
      if (changed) reset(); else resize();
      return geometry.indices.length/6;
    },
    setSurvey(survey, plantShapes = {}, surfaceVertices) {
      if (terrain && source === survey) return {hasCaves: terrain.hasCaves,hasRoots:terrain.plants.some(p => p.joints)};
      const measured = terrainData(survey);
      if (surfaceVertices?.length) {
        if (surfaceVertices.length%27) throw Error("Maillage de surface incomplet.");
        let low=Infinity,high=-Infinity;
        for(let i=1;i<surfaceVertices.length;i+=stride) {
          low=Math.min(low,surfaceVertices[i]); high=Math.max(high,surfaceVertices[i]);
        }
        measured.radius=Math.max(measured.radius,Math.abs(high-measured.centerY),Math.abs(low-measured.centerY));
        measured.surface={vertices:surfaceVertices};
      }
      const domainChanged = terrain?.domain !== measured.domain;
      const pose = !domainChanged && camera();
      const next = gl.isContextLost() ? null : upload(gl, wetGeometry(measured, false));
      const ow = !gl.isContextLost() ? openWaterGeometry(measured) : null;
      ground?.destroy();
      voids?.destroy();
      openWater?.destroy();
      surface?.destroy();
      surface=measured.surface && !gl.isContextLost() ? upload(gl,measured.surface) : null;
      openWater = ow ? upload(gl, ow) : null;
      for (const batch of flora) batch.destroy();
      shapes = plantShapes;
      flora = gl.isContextLost() ? [] : plantBatches(gl, measured, shapes);
      ground = next;
      voids = null;
      source = survey;
      terrain = measured;
      buildGizmo();
      if (domainChanged) reset();
      else restoreCamera(pose);
      return {hasCaves: terrain.hasCaves,hasRoots:terrain.plants.some(p => p.joints)};
    },
    setGizmo(worldX, worldZ, radius, active = true, bearing = null) {
      gizmoState = active ? { worldX, worldZ, radius, bearing, active: true } : null;
      buildGizmo();
      resize();
    },
    setClipZ(fraction) {
      clipFraction = Number.isFinite(fraction) ? Math.max(-1, Math.min(1, fraction)) : 1.0;
      resize();
    },
    pick(clientX, clientY) {
      if (!terrain?.elevation || !lastView || !lastProj) return null;
      const rect = canvas.getBoundingClientRect();
      if (!rect.width || !rect.height) return null;
      const ndcX = ((clientX - rect.left) / rect.width) * 2 - 1;
      const ndcY = 1 - ((clientY - rect.top) / rect.height) * 2;
      return pickTerrainRay(ndcX, ndcY, lastView, lastProj, terrain);
    },
    setMode(next) {
      mode = next === "caves" ? "caves" : "surface";
      resize();
    },
    resize, camera, restoreCamera,
    capture() {
      if (!ground || gl.isContextLost()) throw Error("La vue 3D est indisponible.");
      if (frame) cancelAnimationFrame(frame);
      render();
      return canvas;
    },
    frameCell(cell, radius, refugeBrush=false) {
      if (!terrain || cell < 0 || cell >= terrain.elevation.length) return;
      if (mode==="caves" && terrain.refuges?.length) {
        const x=terrain.worldCenter[0]+((cell%terrain.width)-(terrain.width-1)/2)*terrain.pitch;
        const z=terrain.worldCenter[2]+(Math.floor(cell/terrain.width)-(terrain.height-1)/2)*terrain.pitch;
        const distance=b=>Math.hypot(b.x-x,b.z-z);
        const nearby=terrain.refuges.filter(b=>distance(b)<=(refugeBrush ? radius+terrain.pitch : terrain.pitch*.71));
        if (nearby.length) {
          const b=nearby.reduce((near,next)=>distance(near)<distance(next) ? near : next);
          target=[b.x-terrain.worldCenter[0],b.base_m+b.height_m*.47-terrain.centerY,b.z-terrain.worldCenter[2]];
          yaw=Math.PI-b.bearing*Math.PI/180+.22; tilt=.30;
          zoom=clamp(1.02*Math.max(b.length_m,b.width_m,b.height_m)/terrain.radius,.001,4);
          resize(); return;
        }
      }
      const plant = terrain.plants.find(p => p.cell === cell);
      const top = plant?.height || 0;
      const depth = mode === "caves" ? (plant?.root_depth || 0) : 0;
      target = [((cell % terrain.width) - (terrain.width-1)/2)*terrain.pitch,
        terrain.elevation[cell] - terrain.centerY + .42*(top-depth),
        (Math.floor(cell/terrain.width) - (terrain.height-1)/2)*terrain.pitch];
      zoom = clamp(1.3*Math.max(radius, (top+depth)*.65, plant?.radius || 0, 4*terrain.pitch)/terrain.radius, .003, 5);
      resize();
    },
    reset,
    destroy() {
      if (destroyed) return;
      destroyed = true;
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      listeners.abort();
      ground?.destroy();
      voids?.destroy();
      openWater?.destroy();
      gizmoMesh?.destroy();
      surface?.destroy();
      for (const batch of flora) batch.destroy();
      if (shadowFbo) gl.deleteFramebuffer(shadowFbo);
      if (shadowTex) gl.deleteTexture(shadowTex);
      if (skyVao) gl.deleteVertexArray(skyVao);
      gl.deleteProgram(shaderProgram);
      if (skyProg) gl.deleteProgram(skyProg);
      if (shadowProg) gl.deleteProgram(shadowProg);
      canvas.style.touchAction = touchAction;
      ground = voids = openWater = gizmoMesh = terrain = source = null;
    },
  };
}
