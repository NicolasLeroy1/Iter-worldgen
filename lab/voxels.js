// Orthographic X/Y material section. Each painted cube is stored in substrate
// coordinates so the terrain simulation can carry it through subsequent cycles.
const colors = ["#d9e8ea","#9e8260","#d9ba78","#bb7358","#53463d","#99877b","#e0d9c4",
  "#514d59","#8a7065","#be9770","#b1d5df","#74645e","#658e9b","#61452b","#815d37","#487444","#b88d9e","#82a363",
  "#928a75","#a06041","#9d896a","#a69f52"];
colors[22]="#a16bc0";
const names = ["Air","Limon","Sable","Argile","Tourbe","Gravier","Craie","Basalte","Argilite",
  "Grès","Glace","Limon cendreux","Eau","Bois","Racine","Feuillage","Champignon","Herbes",
  "Maçonnerie","Toiture","Chaussée","Culture"];
names[22]="Cristal";

const rgb = colors.map(c => [1,3,5].map(i => parseInt(c.slice(i,i+2),16)));

export async function readVoxels(project, cycles, window) {
  const response = await fetch("/api/v1/volume", {method:"POST", headers:{"Content-Type":"application/json"},
    body:JSON.stringify({project,cycles,window})});
  if (!response.ok) throw Error(await response.text());
  const bytes = new Uint8Array(await response.arrayBuffer());
  const separator = bytes.findIndex((v,i) => v === 10 && bytes[i+1] === 10);
  if (separator < 0 || bytes.length-separator-2 !== window.size.reduce((a,b) => a*b))
    throw Error("Volume de matériaux invalide.");
  return bytes.subarray(separator+2);
}

// Each plane separates two neighbouring samples. Coalesce coplanar faces
// of one material so a solid block draws as six quads, at any sample pitch.
export function voxelGeometry(data, size) {
  const vertices=[], indices=[], strides=[1,size[0],size[0]*size[1]];
  for (let axis=0;axis<3;axis++) {
    const u=(axis+1)%3, v=(axis+2)%3, width=size[u], height=size[v];
    const mask=new Int16Array(width*height);
    for (let plane=0;plane<=size[axis];plane++) {
      for (let j=0;j<height;j++) for (let i=0;i<width;i++) {
        const at=plane*strides[axis]+i*strides[u]+j*strides[v];
        const left=plane ? data[at-strides[axis]] : 0, right=plane<size[axis] ? data[at] : 0;
        mask[j*width+i]=left && !right ? left : right && !left ? -right : 0;
      }
      for (let j=0;j<height;j++) for (let i=0;i<width;) {
        const at=j*width+i, face=mask[at];
        if (!face) {i++; continue;}
        let across=1, rows=1;
        while (i+across<width && mask[at+across]===face) across++;
        outer: while (j+rows<height) {
          for (let k=0;k<across;k++) if (mask[at+rows*width+k]!==face) break outer;
          rows++;
        }
        for (let k=0;k<rows;k++) mask.fill(0,at+k*width,at+k*width+across);
        if (indices.length>=600000) throw Error("Ce bloc contient plus de 100 000 faces. Ajustez le pas ou le centre.");
        const base=vertices.length/9, norm=[0,0,0], pt=[0,0,0], tint=rgb[Math.abs(face)];
        norm[axis]=Math.sign(face); pt[axis]=plane-size[axis]/2;
        for (const [du,dv] of [[0,0],[across,0],[across,rows],[0,rows]]) {
          pt[u]=i+du-size[u]/2; pt[v]=j+dv-size[v]/2;
          vertices.push(...pt,...norm,tint[0]/255,tint[1]/255,tint[2]/255);
        }
        if (face>0) indices.push(base,base+1,base+2,base,base+2,base+3);
        else indices.push(base,base+2,base+1,base,base+3,base+2);
        i+=across;
      }
    }
  }
  return {vertices:new Float32Array(vertices),indices:new Uint32Array(indices)};
}

// Paint one dyadic cell by path copying so history and untouched siblings keep
// their values. An inherited octant still reveals the layers painted below it.
export function paintOctant(blocks, point, depth, material) {
  const index = blocks.findLastIndex(b => point.every((v,k) =>
    v >= b.origin[k] && v < b.origin[k] + (b.extent_m ?? b.size[k]*b.pitch)));
  if (index < 0) throw Error("Cliquez dans un bloc du substrat.");
  let block = blocks[index];
  // Retain rectangular imports exactly. A transparent cubic overlay fits
  // entirely inside the import, including at a cropped edge.
  const overlay = !("octree" in block);
  if (overlay) {
    if (blocks.length >= 64) throw Error("Les 64 blocs du projet sont utilisés.");
    const span = block.size.map(n => n * block.pitch);
    const side = Math.min(...span);
    const origin = block.origin.map((v,k) =>
      v + Math.min(Math.floor((point[k]-v)/side)*side, span[k]-side));
    block = {origin,extent_m:side,octree:255};
  }
  function paint(node, origin, side, level) {
    if (level === depth) return material;
    const half = side / 2, middle = origin.map(v => v + half);
    if (middle.some((v,k) => v === origin[k] || v === origin[k] + side))
      throw Error("Cette subdivision dépasse la précision des coordonnées.");
    const child = point.reduce((bits,v,k) => bits | (Number(v >= middle[k]) << k), 0);
    const next = Array.isArray(node) ? node.slice() : Array(8).fill(node);
    next[child] = paint(next[child], origin.map((v,k) => (child >> k) & 1 ? middle[k] : v), half, level+1);
    return typeof next[0] === "number" && next.every(v => v === next[0]) ? next[0] : next;
  }
  const octree = paint(block.octree,block.origin,block.extent_m,0);
  return overlay ? [...blocks,{...block,octree}] : blocks.map((b,k) => k === index ? {...block,octree} : b);
}

export function voxelSection(form, state, apply, orbit) {
  const fields = form.elements, canvas = form.querySelector("canvas"), status = form.querySelector("output");
  const ctx = canvas.getContext("2d"), w = canvas.width, h = canvas.height;
  fields.material.replaceChildren(...names.slice(0,13).map((label,id) => new Option(label,String(id))));
  for (let d=1;d<=52;d++)
    fields.octant_depth.add(new Option("Niveau "+d+" · côté ÷ "+(2**d).toLocaleString("fr"),String(d)));
  fields.octant_depth.onchange=() => {fields.diameter.disabled=fields.octant_depth.value!=="";};
  function validatePitch() {
    fields.step.setCustomValidity(fields.step.valueAsNumber > 0 ? "" : "Le pas doit être positif.");
  }
  let shown, sequence = 0;
  function clear() {
    sequence++; shown = null; canvas.hidden = true; status.textContent = "";
  }
  async function load() {
    clear();
    const id = sequence, {project, cycles} = state();
    const step = fields.step.valueAsNumber, cz = fields.cz.valueAsNumber;
    const origin = [fields.cx.valueAsNumber-Math.floor(w/2)*step,fields.cy.valueAsNumber-Math.floor(h/2)*step,cz];
    validatePitch();
    if (!form.reportValidity()) return;
    status.textContent = "Lecture du volume…";
    try {
      const data=await readVoxels(project,cycles,{origin,size:[w,h,1],pitch:step});
      if (id!==sequence) return;
      const pixels=ctx.createImageData(w,h);
      for (let i=0;i<data.length;i++) {
        const offset=((h-1-Math.floor(i/w))*w+i%w)*4;
        pixels.data.set(rgb[data[i]],offset); pixels.data[offset+3]=255;
      }
      ctx.putImageData(pixels,0,0); canvas.hidden=false;
      shown = {origin,step,data,project,cycles};
      status.textContent = "Cycle "+cycles+" · Survolez la coupe pour mesurer un voxel.";
    } catch (error) {if (id === sequence) status.textContent=error.message;}
  }
  function position(e) {
    const rect = canvas.getBoundingClientRect();
    const ix = Math.min(w-1,Math.max(0,Math.floor((e.clientX+0.5-rect.left)*w/rect.width)));
    const iy = h-1-Math.min(h-1,Math.max(0,Math.floor((e.clientY+0.5-rect.top)*h/rect.height)));
    return [shown.origin[0]+ix*shown.step,shown.origin[1]+iy*shown.step,shown.origin[2],shown.data[iy*w+ix]];
  }
  canvas.onpointermove = e => {
    if (!shown) return;
    const [x,y,z,m]=position(e);
    status.textContent=names[m]+" · X "+x.toFixed(2)+" · Y "+y.toFixed(2)+" · Z "+z.toFixed(2)+" m";
  };
  canvas.onclick = async e => {
    if (!shown || !form.reportValidity()) return;
    if (shown.cycles!==0) {status.textContent="Pour sculpter le substrat, affichez le cycle 0.";return;}
    const {project,shape}=state(), n=fields.diameter.valueAsNumber, pitch=shown.step;
    if (fields.octant_depth.value) {
      try {
        const blocks=paintOctant(project.voxel_bricks || [],position(e).slice(0,3),
          Number(fields.octant_depth.value),Number(fields.material.value));
        apply({...project,voxel_bricks:blocks});
        await load();
      } catch (error) {status.textContent=error.message;}
      return;
    }
    if ((project.voxel_bricks?.length || 0)>=64) {status.textContent="Les 64 blocs du projet sont utilisés.";return;}
    const origin=position(e).slice(0,3).map(v => v-n*pitch/2);
    const [x,y,z]=origin, end=n*pitch;
    if (x<shape.origin[0] || z<shape.origin[1] || x+end>shape.origin[0]+shape.width*shape.pitch ||
        z+end>shape.origin[1]+shape.height*shape.pitch || y < -32768 || y+end>32768) {
      status.textContent="Le cube doit tenir dans les limites du terrain.";return;
    }
    const brick={origin,extent_m:end,octree:Number(fields.material.value)};
    apply({...project,voxel_bricks:[...(project.voxel_bricks||[]),brick]});
    await load();
  };
  form.onsubmit = e => {e.preventDefault();load();};
  fields.orbit.onclick = () => {
    validatePitch();
    if (form.reportValidity() && fields.step.valueAsNumber>0)
      orbit({center:[fields.cx.valueAsNumber,fields.cy.valueAsNumber,fields.cz.valueAsNumber],pitch:fields.step.valueAsNumber});
  };
  fields.probe.onclick = () => {
    const {point,elevation}=state();
    fields.cx.value=point[0]; fields.cz.value=point[1];fields.cy.value=elevation;
    load();
  };
  for (const field of [fields.cx,fields.cy,fields.cz,fields.step]) field.oninput=clear;
  fields.step.oninput = () => {validatePitch(); clear();};
  return clear;
}
