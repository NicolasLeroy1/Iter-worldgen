// The first three entries and the next three entries correspond to the specimen sheet.
const forms = {
  giant_tree: [["natural", "Couronne ramifiée"], ["windswept", "Port en drapeau"], ["weeping", "Saule d’ambre"]],
  giant_mushroom: [["natural", "Chapeau en dôme"], ["bell", "Cloche d’opale"], ["shelves", "Consoles de soufre"]],
  forest: [["natural", "Boisement libre"], ["glade", "Clairière"], ["avenue", "Allée à deux lisières"]],
  herbs: [["natural", "Prairie"], ["ribbon", "Ruban sinueux"], ["ring", "Rond de fées"]],
  beach: [["natural", "Estran continu"], ["crescent", "Croissant"], ["bars", "Bancs successifs"]],
  building: [["natural", "Bâtiment local"], ["cottage", "Chaumière"], ["tower", "Tour de guet"],
    ["mill", "Moulin de rive"], ["market", "Halle du marché"], ["storehouse", "Entrepôt"],
    ["workshop", "Atelier"], ["farmstead", "Corps de ferme"], ["fishery", "Pêcherie de rive"],
    ["refuge", "Refuge souterrain"]],
  farm: [["natural", "Champs cultivés"], ["vineyard", "Vignoble en rangs"]],
};
const specimen = new Image();
specimen.src = "/gallery/plant-forms.webp";
const tone = {forest: [44, 99, 72], herbs: [94, 126, 67], beach: [167, 118, 49]};
const swatches = new Map();

function smooth(a, b, x) {
  const t = Math.max(0, Math.min(1, (x - a) / (b - a)));
  return t*t*(3-2*t);
}

// Same normalized forward/right footprint as recipe::Form. The terrain solver also applies habitat and masks.
function weight(form, a, b, spread) {
  const band = (d, w) => 1 - smooth(.55, 1, Math.abs(d) / (w*spread));
  switch (form) {
    case "glade": return smooth(.40*spread, .40*spread+.15, Math.hypot(a,b));
    case "avenue": return band(Math.abs(b)-.42, .15);
    case "ribbon": return band(b-.30*Math.sin(3.4*a), .16);
    case "ring": return band(Math.hypot(a,b)-.62, .15);
    case "crescent": return band(a-.24+.85*b*b, .23);
    case "bars": {
      const phase = (a+.20*b*b)/.38;
      return band(phase-Math.round(phase), .22);
    }
    default: return 1;
  }
}

export function footprintStamp(kind, form, spread = 1, flowers = false) {
  if (!tone[kind]) return null;
  const key = [kind, form, spread, flowers].join("/");
  if (swatches.has(key)) return swatches.get(key);
  const canvas = document.createElement("canvas");
  const size = canvas.width = canvas.height = 96;
  const ctx = canvas.getContext("2d"), pixels = ctx.createImageData(size, size);
  const [r,g,blue] = flowers ? [178,83,133] : tone[kind];
  for (let y=0; y<size; y++) for (let x=0; x<size; x++) {
    const a=2*(x+.5)/size-1, b=2*(y+.5)/size-1;
    const alpha = (1-smooth(.72,1,Math.hypot(a,b))) * weight(form,a,b,spread);
    const i = (y*size+x)*4;
    pixels.data[i]=r; pixels.data[i+1]=g; pixels.data[i+2]=blue; pixels.data[i+3]=255*alpha;
  }
  ctx.putImageData(pixels,0,0);
  if (swatches.size >= 24) swatches.delete(swatches.keys().next().value);
  swatches.set(key,canvas);
  return canvas;
}

export function artControls(container, heading) {
  const select = container.querySelector("select"), scale = container.querySelector('[name=art_spread]');
  const flower = container.querySelector('[type=checkbox]'), canvas = container.querySelector("canvas");
  const scaleLabel = container.querySelector("[data-scale-label]");
  const height = container.querySelector('[name=tree_height]');
  const grade = container.querySelector('[name=max_road_grade_pct]');
  const roots = container.querySelector('[name=root_axes]');
  const structure = ["twig_length_m","specimen_seed"].map(name => container.querySelector(`[name=${name}]`));
  const radius = container.querySelector('[name=twig_radius]');
  const centre = container.querySelector('[data-twig-center]');
  const axes = [...centre.querySelectorAll('input')];
  function updateFocus() {
    const active = !radius.disabled && radius.value !== "";
    centre.hidden = !active;
    axes.forEach(input => {input.disabled = !active;});
    structure[0].required = active;
  }
  radius.addEventListener("input", updateFocus);
  let kind;
  function paint() {
    if (!forms[kind] || scale.disabled) return;
    const value = Number(scale.value) || 1, form = select.value;
    const plant = kind === "giant_tree" || kind === "giant_mushroom";
    scaleLabel.textContent = plant ? (kind === "giant_tree" ? "Envergure (×)" : "Largeur du chapeau (×)")
      : form === "glade" ? "Ouverture (×)" : form !== "natural" ? "Largeur des bandes (×)"
      : {forest:"Espacement des arbres (×)", herbs:"Taille des touffes (×)", beach:"Portée du dépôt (×)"}[kind];
    const ctx = canvas.getContext("2d"), w = canvas.width, h = canvas.height;
    ctx.clearRect(0,0,w,h);
    if (plant) {
      if (!specimen.naturalWidth) return;
      const i = forms[kind].findIndex(([name]) => name === form) + (kind === "giant_mushroom" ? 3 : 0);
      const side = specimen.naturalHeight, width = h*value;
      ctx.drawImage(specimen, i*side, 0, side, side, (w-width)/2, 0, width, h);
    } else {
      ctx.save();
      ctx.translate(w/2,h/2);
      ctx.rotate(((heading.valueAsNumber || 0)-90)*Math.PI/180);
      const size = h-8;
      ctx.drawImage(footprintStamp(kind,form,value,flower.checked),-size/2,-size/2,size,size);
      ctx.restore();
    }
  }
  specimen.addEventListener("load",paint);
  container.addEventListener("input",paint);
  heading.addEventListener("input",paint);
  function set(next, op) {
    kind = next;
    height.disabled = kind !== "giant_tree" && kind !== "giant_mushroom";
    height.parentElement.hidden = height.disabled;
    roots.disabled=kind !== "giant_tree";
    roots.parentElement.hidden=roots.disabled;
    roots.value=op?.root_axes ?? "";
    for (const field of structure) {
      field.disabled=field.name==="specimen_seed" ? height.disabled : roots.disabled;
      field.parentElement.hidden=field.disabled;
      field.value=op?.[field.name] ?? "";
    }
    radius.disabled = roots.disabled;
    radius.parentElement.hidden = radius.disabled;
    radius.value = op?.twig_focus?.radius_m ?? "";
    axes.forEach((f,i) => {f.value = op?.twig_focus?.center_m[i] ?? 0;});
    updateFocus();
    height.value = op?.height_m ?? (op || kind!=="giant_tree" ? "" : 180);
    op ??= {};
    grade.disabled = !["road","town","port","building","farm"].includes(kind);
    grade.parentElement.hidden = grade.disabled;
    grade.value = op.max_road_grade_pct ?? "";
    select.disabled = !forms[kind];
    select.parentElement.hidden = select.disabled;
    container.hidden = select.disabled && grade.disabled;
    scale.disabled = select.disabled || kind === "building" || kind === "farm";
    scale.parentElement.hidden = scale.disabled;
    canvas.hidden = scale.disabled;
    flower.disabled = kind !== "herbs";
    flower.parentElement.hidden = flower.disabled;
    if (select.disabled) return;
    select.replaceChildren(...forms[kind].map(([value,label]) => new Option(label,value)));
    select.value = op.form || "natural";
    scale.value = op.spread ?? 1;
    flower.checked = kind === "herbs" && Boolean(op.flowering);
    paint();
  }
  function values() {
    if (container.hidden) return {};
    return {...Object.fromEntries(structure.filter(f => !f.disabled && f.value !== "").map(f => [f.name,f.valueAsNumber])),
      ...(!radius.disabled && radius.value && {twig_focus:{center_m:axes.map(f => f.valueAsNumber || 0),radius_m:radius.valueAsNumber}}),
      ...(!roots.disabled && roots.value && {root_axes:roots.valueAsNumber}),
      ...(!height.disabled && height.value && {height_m:height.valueAsNumber}),
      ...(!grade.disabled && grade.value!=="" && {max_road_grade_pct:grade.valueAsNumber}),
      ...(!select.disabled && select.value !== "natural" && {form:select.value}),
      ...(!scale.disabled && scale.valueAsNumber !== 1 && {spread:scale.valueAsNumber}),
      ...(kind === "herbs" && flower.checked && {flowering:true})};
  }
  return {set, values};
}
