import { unpack, paint, frame, cell, draw, profile, section, growthLayers } from "./map.js";
import { sculptEditor } from "./sculpt.js";
import { studio } from "./story.js";
import { mountProjectStudio } from "./project.js";
const $ = id => document.getElementById(id);
const map = $("map");
const models = new Map();
function option(label, value) {
  return new Option(label, String(value));
}
function registerModels(entries) {
  for (const entry of entries) {
    models.set(entry.id, entry);
    $("model").add(option(entry.label, entry.id));
  }
}
["Nord", "Nord-est", "Est", "Sud-est", "Sud", "Sud-ouest", "Ouest", "Nord-ouest"].forEach((v, i) => $("bearing").add(option(v, i * 45)));
$("bearing").value = "45";
for (let i = 1; i <= 5; i++) $("strength").add(option(String(i), i));
$("strength").value = "3";
const layers = {
  relief: ["Relief", "Océan", "#367a80,#9dbbb0,#d5c596,#769966", "Terres émergées"],
  soil: ["Sols", "Sable", "#ead8a3,#c7916d,#786f56,#787985", "Roches · sol exact au relevé"],
  rain: ["Pluies", "Faible", "#e8d596,#346f78", "Forte"],
  ash: ["Retombées", "0 m", "#9dbbb0,#704f53", "≥ 2 m"]
};
layers.water = ["Eau libre", "Sec", "#e6dfc6,#2a6890", "Eau profonde"];
layers.erosion = ["Érosion", "Dépôt", "#ac8768,#d9cc98,#605258", "Incision"];
layers.sculpt = ["Décapage et dépôt", "Perte", "#985d48,#e2dec7,#387c78", "Gain · dernière opération"];
for (const [key, { name, color, maxDepth }] of Object.entries(growthLayers)) {
  layers[key] = [name, "Épaisseur équivalente · 0 m", "#ece7d3," + color, "≥ " + maxDepth + " m"];
}
const model = () => data?.model;
const isMassif = () => data?.model === "massif";
const supportsGrowth = key => data?.[key] || models.get(model())?.operations?.includes(key);
let recipe = null,
  data = null,
  raster = null,
  focus = -1,
  layer = "relief",
  tool = "probe",
  before = false,
  busy = false;
let playhead = -1;
let editor, artist;
const openModels = new Map();
let point = [0, 0],
  pointer = null;
function status(message) {
  $("status").textContent = message;
  $("status").hidden = !message;
}
function lock(value) {
  busy = value;
  for (const id of ["ingredients", "edit", "focus", "open", "save", "print", "cut", "dem", "volume", "timeline", "model", "sculpt-edit", "story-edit"]) $(id).disabled = value || !data && id !== "open";
  if (!$("story-page").hidden && !artist?.canPrint()) $("print").disabled = true;
  $("settings").setAttribute("aria-busy", String(value));
}
function redraw() {
  if (!data || !raster) return;
  const weatherBrush = !$("world-page").hidden && tool !== "probe" && pointer && !before;
  const story = !$("story-page").hidden;
  const view = $("story-view").value;
  const traces = story && view === "traces" ? artist?.changeMap() : null;
  const marks = story && view === "placement" ? artist?.footprints() || [] : before ? [] : recipe.events || [];
  draw(map, data, traces || raster, focus, point, marks, editor?.marker() || (weatherBrush ? eventAt(pointer) : null));
  const i = cell(data, point);
  if (i < 0) return;
  const zone = data.cover[4 * i],
    soil = data.cover[4 * i + 1];
  $("point-name").textContent = models.get(model())?.habitats?.[zone]?.label ?? (zone ? "Terre émergée" : "Fond marin");
  $("coords").textContent = "X " + Math.round(point[0]) + " · Z " + Math.round(point[1]);
  $("alt").textContent = data.elevation[i].toLocaleString("fr", {
    maximumFractionDigits: 1
  }) + " m";
  $("wet").textContent = data.rain[i].toLocaleString("fr", {
    maximumFractionDigits: 2
  }) + " ×";
  $("fall").textContent = (data.ash[i] * 100).toLocaleString("fr", {
    maximumFractionDigits: 1
  }) + " cm";
  if (isMassif()) $("point-name").textContent = layer === "erosion" ? data.erosion[i].toLocaleString("fr", {
    maximumFractionDigits: 2
  }) + " m d’incision nette" : "Massif";
  if (layer === "soil") $("point-name").textContent = zone ? ["Limon", "Sable", "Argile", "Tourbe", "Gravier", "Craie", "Basalte", "Argilite", "Grès", "Glace de mer", "Limon cendreux"][soil] : "Fond marin";
  if (model()==="workbench" && layer!=="soil") $("point-name").textContent=data.elevation[i]>0?"Terre émergée":"Fond marin";
  if (layer==="water") $("point-name").textContent=data.water[i].toLocaleString("fr",{maximumFractionDigits:2})+" m d’eau";
  if (growthLayers[layer]) $("point-name").textContent = growthLayers[layer].name + " · "
    + (data[layer]?.[i] ?? 0).toLocaleString("fr", {maximumFractionDigits: 2}) + " m d’épaisseur équivalente";
  if (layer==="sculpt") $("point-name").textContent=(data.sculpt[i]>0?"+":"")+data.sculpt[i].toLocaleString("fr",{maximumFractionDigits:2})+" m";
  profile($("profile"), data, i);
}
function lightMap() {
  const [name, low, gradient, high] = layers[layer];
  const ramp = document.createElement("i");
  ramp.style.background = "linear-gradient(90deg," + gradient + ")";
  $("legend").replaceChildren(document.createTextNode(low), ramp, document.createTextNode(high));
  if (layer === "ash" && data && data.ash_emitted > 0) {
    const summary = document.createElement("span");
    summary.textContent = " · " + (data.ash_exported / data.ash_emitted * 100).toLocaleString("fr", {
      maximumFractionDigits: 1
    }) + " % du volume hors du domaine de dépôt";
    $("legend").append(summary);
  }
  if (layer === "soil") ramp.style.background = "linear-gradient(90deg,#ead8a3 25%,#c7916d 25% 50%,#786f56 50% 75%,#787985 75%)";
  for (const b of $("layers").children) {
    const key = b.dataset.layer;
    b.hidden = key === "water" && !data?.water || key === "erosion" && !isMassif()
      || key === "soil" && isMassif() || growthLayers[key] && !supportsGrowth(key);
    b.setAttribute("aria-pressed", String(b.textContent === name));
  }
  if (data) raster = paint(data, layer, Number($("light").value), models.get(model())?.habitats);
  redraw();
}
for (const [id, [name]] of Object.entries(layers)) {
  const b = document.createElement("button");
  b.textContent = name;
  b.dataset.layer = id;
  b.onclick = () => {
    layer = id;
    lightMap();
  };
  $("layers").append(b);
}
$("light").onchange = lightMap;
const minerals = ["loam","sand","clay","peat","gravel","chalk","basalt","mudstone","sandstone","sea_ice","ash_loam"];
const mineralNames = ["Limon","Sable","Argile","Tourbe","Gravier","Craie","Basalte","Argilite","Grès","Glace de mer","Limon cendreux"];
let materialEdits = {};
minerals.forEach((key,i) => $("material-id").add(option(mineralNames[i],key)));
function showMaterial() {
  const key = $("material-id").value, values = materialEdits[key];
  $("material-custom").checked = Boolean(values);
  for (const id of ["cohesion","weathering"]) {
    $(id).disabled = !values;
    $(id).value = values?.[id] ?? "";
    $(id).placeholder = "Valeur du substrat";
  }
}
$("material-id").onchange = showMaterial;
$("material-custom").onchange = () => {
  const key = $("material-id").value;
  if ($("material-custom").checked) materialEdits[key] = {cohesion:0.5,weathering:1};
  else delete materialEdits[key];
  showMaterial();
};
for (const id of ["cohesion","weathering"]) $(id).oninput = () => {
  materialEdits[$("material-id").value][id] = $(id).valueAsNumber;
};
function formFromRecipe() {
  materialEdits = structuredClone(recipe.materials || {});
  $("material-panel").hidden = $("volume").hidden = !models.get(model()).native_volume;
  for (const id of ["op-x","op-z"]) {
    $(id).max = models.get(model()).coordinate_limit || 32768;
    $(id).min = -Number($(id).max);
  }
  showMaterial();
  $("variation").value = recipe.variation;
  $("model").value = model();
  const container = $("dials");
  container.replaceChildren();
  for (const control of models.get(model()).controls || []) {
    const field = document.createElement(control.choices ? "select" : "input");
    if (control.choices) {
      control.choices.forEach((value, i) => field.add(option(value, i)));
    } else {
      field.type = "number";
      field.min = control.min;
      field.max = control.max;
      field.step = control.step || 1;
      field.required = true;
    }
    field.dataset.key = control.key;
    field.value = recipe[control.key];
    const label = document.createElement("label");
    label.append(control.label, field);
    container.append(label);
  }
}
function collect() {
  const next = structuredClone(recipe);
  next.variation = $("variation").valueAsNumber;
  if (models.get(model()).native_volume) {
    if (Object.keys(materialEdits).length) next.materials = structuredClone(materialEdits);
    else delete next.materials;
  }
  for (const field of $("dials").querySelectorAll("[data-key]")) {
    next[field.dataset.key] = Number(field.value);
  }
  return next;
}
function eventAt(p) {
  return {
    kind: tool,
    x: Math.round(p[0]),
    z: Math.round(p[1]),
    radius: Number($("radius").value),
    bearing: Number($("bearing").value),
    strength: Number($("strength").value)
  };
}
function updateTools() {
  $("radius-value").textContent = $("radius").value + " m";
  $("brush").hidden = tool === "probe" || before;
  for (const b of document.querySelectorAll("[data-tool]")) b.setAttribute("aria-pressed", String(b.dataset.tool === tool));
  $("tool-help").textContent = before ? "État précédant les événements locaux." : {
    probe: "Cliquez sur la carte pour fixer un relevé.",
    rain: "Placez l’origine de l’averse. La pluie décroît sous le vent et alimente les bassins.",
    ash: "Placez le panache. Les grains lourds tombent près de la source, les fines voyagent plus loin."
  }[tool];
  const events = recipe?.events || [];
  $("events").replaceChildren();
  events.forEach((e, i) => {
    const li = document.createElement("li"),
      label = document.createElement("span"),
      info = document.createElement("small"),
      remove = document.createElement("button");
    label.textContent = (e.kind === "rain" ? "Averse" : "Cendres") + " · ";
    info.textContent = e.radius + " m · " + e.bearing + "°";
    remove.textContent = "×";
    remove.title = "Retirer cet événement";
    remove.setAttribute("aria-label", remove.title);
    remove.onclick = () => {
      const next = collect();
      next.events.splice(i, 1);
      load(next, focus, false);
    };
    label.append(info);
    li.append(label, remove);
    $("events").append(li);
  });
  $("compare").hidden = !events.length;
  $("compare").classList.toggle("on", before);
  $("compare").textContent = before ? "Revenir à la carte éditée" : "Voir avant les événements";
}
async function load(next, targetFocus, reference = false, tick = -1, reset = false) {
  if (busy) return false;
  lock(true);
  status("Calcul du terrain et des dépôts…");
  try {
    const input = next && structuredClone(next);
    if (input && reference) delete input.events;
    const resp = await fetch("/sample", {
      method: "POST",
      headers: {
        "Content-Type": "application/json"
      },
      body: JSON.stringify({
        recipe: input,
        focus: targetFocus, cycles: tick
      })
    });
    if (!resp.ok) throw Error(await resp.text());
    const measured = unpack(await resp.json());
    const recenter = !data || measured.model !== data.model || focus !== targetFocus || measured.recipe.variation !== recipe.variation || (measured.regions || []).some((p, i) => p.x !== data.regions[i]?.x || p.z !== data.regions[i]?.z);
    const changedModel = !data || measured.model !== data.model;
    data = measured;
    raster = null;
    playhead = tick;
    focus = targetFocus;
    before = reference;
    recipe = reference ? next : data.recipe;
    openModels.set(model(), {recipe, focus, tick});
    if (recenter || cell(data, point) < 0) {
      const pin = data.regions[Math.max(0, focus)];
      point = pin ? [pin.x, pin.z] : isMassif() && cell(data,[0,-1300]) >= 0 ? [0,-1300] : [0,0];
    }
    $("focus").replaceChildren(option("Tout le terrain", -1), ...data.regions.map((pin, i) => option(pin.name, i)));
    $("focus").closest("label").hidden = !data.regions.length;
    $("focus").value = String(focus);
    if (layer === "water" && !data.water || isMassif() && layer === "soil" || !isMassif() && layer === "erosion"
      || growthLayers[layer] && !supportsGrowth(layer)) layer = "relief";
    $("area-name").textContent = focus < 0 ? (recipe.title || models.get(model()).label) : data.regions[focus].name;
    editor.sync(recipe,data,tick,reset||changedModel,models.get(model()).operations);
    formFromRecipe();
    updateTools();
    lightMap();
    status("");
    artist.refresh();
    return true;
  } catch (error) {
    status(error.message || "Calcul interrompu.");
    if (data) editor.sync(recipe,data,playhead,false,models.get(model()).operations);
    $("focus").value = String(focus);
    if (data) $("model").value = model();
    return false;
  } finally {
    lock(false);
  }
}
$("settings").onsubmit = e => {
  e.preventDefault();
  load(collect(), focus);
};
function openModel(id) {
  const saved = openModels.get(id);
  if (saved) {
    load(saved.recipe, saved.focus, false, saved.tick, true);
    return;
  }
  const entry = models.get(id);
  if (!entry) {
    status("Modèle de terrain inconnu.");
    return;
  }
  load({...entry.recipe, variation: recipe?.variation ?? entry.recipe.variation}, -1, false, -1, true);
}
$("model").onchange = () => openModel($("model").value);
$("roll").onclick = () => {
  $("variation").value = crypto.getRandomValues(new Uint32Array(1))[0] >>> 1;
};
$("focus").onchange = e => load(collect(), Number(e.target.value), before, playhead);
$("compare").onclick = () => load(collect(), focus, !before, playhead);
for (const b of document.querySelectorAll("[data-tool]")) b.onclick = () => {
  tool = b.dataset.tool;
  updateTools();
  redraw();
};
for (const id of ["radius", "bearing", "strength"]) $(id).oninput = () => {
  updateTools();
  redraw();
};
function position(e) {
  const rect = map.getBoundingClientRect();
  return frame(map, data).world(e.clientX - rect.left, e.clientY - rect.top);
}
async function clickAt(p) {
  if (busy || !data || cell(data, p) < 0) return;
  if(artist.place(p) || editor.place(p)) {point=p; redraw(); return;}
  if (!$("story-page").hidden || !$("sculpt-page").hidden || tool === "probe" || before) {
    point = p;
    redraw();
    return;
  }
  if ((recipe.events || []).length >= 16) {
    status("La recette contient déjà seize événements.");
    return;
  }
  const added = eventAt(p);
  const limit = models.get(model()).coordinate_limit || 32768;
  if (Math.abs(added.x) > limit || Math.abs(added.z) > limit) {
    status("Placez la source dans les limites du relevé régional (±4 096 m).");
    return;
  }
  const next = collect();
  (next.events ??= []).push(added);
  if (await load(next, focus)) {
    point = p;
    redraw();
  }
}
let paintFrame = 0;
map.onpointermove = e => {
  if (!data || $("world-page").hidden || tool === "probe" || before) return;
  const p = position(e);
  pointer = cell(data, p) >= 0 ? p : null;
  if (!paintFrame) paintFrame = requestAnimationFrame(() => {
    paintFrame = 0;
    redraw();
  });
};
map.onpointerleave = () => {
  pointer = null;
  if (tool !== "probe") redraw();
};
map.onclick = e => {
  if (data) clickAt(position(e));
};
map.onkeydown = e => {
  if (!data || busy) return;
  if (e.key === "Enter") {
    e.preventDefault();
    clickAt(point);
    return;
  }
  const d = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1]
  }[e.key];
  if (!d) return;
  e.preventDefault();
  const p = point.map((v, i) => v + d[i] * data.pitch * (e.shiftKey ? 15 : 1));
  if (cell(data, p) >= 0) {
    point = p;
    redraw();
  }
};
function download(blob, name) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
$("open").onclick = () => $("file").click();
$("file").onchange = async e => {
  const file = e.target.files[0];
  if (!file) return;
  try {
    if (file.size > 8 * 1024 * 1024) throw Error("Fichier trop volumineux.");
    const obj = JSON.parse(await file.text()),
      candidate = obj?.recipe ?? obj;
    if (!candidate || typeof candidate !== "object" || Array.isArray(candidate)) throw Error("Recette JSON attendue.");
    await load(candidate, -1, false, -1, true);
  } catch (error) {
    status(error.message);
  }
  e.target.value = "";
};
$("save").onclick = () => download(new Blob([JSON.stringify(recipe, null, 2) + "\n"], {
  type: "application/json"
}), (model()+"-") + recipe.variation + ".json");
$("print").onclick = () => !$("story-page").hidden && $("story-view").value === "plate" ? artist.exportPrint() : map.toBlob(blob => {
  if (blob) download(blob, (model()+"-") + recipe.variation + "-" + layer + (before ? "-avant" : "") + ".png");
});
editor = sculptEditor({
  commit: passes => load({...collect(),passes},focus),
  preview: tick => load(collect(),focus,before,tick),
  probe: () => point, redraw, status, download
});
artist = studio({
  registerModels, setView: () => panel("story"), redraw,
  current: () => ({recipe: before ? data?.recipe : recipe, data, focus, cycles:playhead}),
  open: next => load(next,-1,false,-1,true), append: steps=>editor.append(steps), status, download
});
function panel(name) {
  for (const id of ["story","sculpt","world"]) {
    $(id+"-page").hidden = id !== name;
    $("tab-"+id).setAttribute("aria-pressed",String(id===name));
  }
  const story = name === "story";
  const view = $("story-view").value;
  const art = story && view === "plate";
  const traces = story && view === "traces";
  $("art-tools").hidden = !story;
  for (const id of ["plate-palette","plate-angle","plate-relief"]) $(id).closest("label").hidden = !art;
  $("trace-control").hidden = $("trace-summary").hidden = !traces;
  $("art-print").hidden = true;
  $("map").style.visibility = art ? "hidden" : "visible";
  $("map").tabIndex = art ? -1 : 0;
  $("layers").hidden = $("dem").hidden = story;
  $("view-label").textContent = story ? {plate:"Planche de paysage",placement:"Implantation du motif",traces:"Évolution du relief"}[view] : "Relevé de terrain";
  $("print").disabled = busy || !data;
  $("print").textContent = art ? "Planche PNG ↓" : "Carte PNG ↓";
  document.querySelector(".map-key").hidden = document.querySelector("footer").hidden = story;
  document.querySelector("article").classList.toggle("art-view",story);
  document.querySelector("article").classList.toggle("trace-view",traces);
  pointer = null;
  status("");
  artist.refresh();
  redraw();
}
for (const id of ["story","sculpt","world"]) $("tab-"+id).onclick=()=>panel(id);
$("dem").onclick=()=>{
  // ESRI ASCII Grid stores north first. GIS northing is the negative of world Z.
  const key = {relief:"elevation", soil:"cover"}[layer] || layer;
  const rows=["ncols "+data.width,"nrows "+data.height,"xllcorner "+data.origin[0],
    "yllcorner "+(-data.origin[1]-data.height*data.pitch),"cellsize "+data.pitch,"NODATA_value -9999"];
  for(let y=0;y<data.height;y++){
    const row=[];
    for(let x=0;x<data.width;x++){
      const i=y*data.width+x;
      row.push(key==="cover" ? data.cover[4*i+1] : (data[key]?.[i] ?? 0).toFixed(5));
    }
    rows.push(row.join(" "));
  }
  download(new Blob([rows.join("\n")+"\n"],{type:"text/plain"}),model()+"-"+layer+".asc");
};
function volumeSettings() {
  return {bottom:$("volume-bottom").valueAsNumber,top:$("volume-top").valueAsNumber,vertical_pitch:$("volume-pitch").valueAsNumber};
}
function volumeSize() {
  const {bottom,top,vertical_pitch:step} = volumeSettings();
  const levels = Math.ceil((top-bottom)/step), size = levels*data.width*data.height;
  $("volume-size").textContent = size > 0 ? data.width+" × "+levels+" × "+data.height+" · "+(size/1048576).toFixed(1)+" Mio" : "Choisissez une tranche verticale.";
  $("save-volume").disabled = !(size > 0 && size <= 64*1048576);
}
$("volume").onclick = () => {volumeSize(); $("volume-dialog").showModal();};
$("volume-form").oninput = volumeSize;
$("cancel-volume").onclick = () => $("volume-dialog").close();
$("volume-form").onsubmit = async e => {
  e.preventDefault();
  $("save-volume").disabled = true;
  try {
    const payload = {recipe:structuredClone(recipe),cycles:playhead,...volumeSettings()};
    if (before) delete payload.recipe.events;
    const resp = await fetch("/api/v1/volume",{method:"POST",headers:{"Content-Type":"application/json"},body:JSON.stringify(payload)});
    if (!resp.ok) throw Error(await resp.text());
    download(await resp.blob(),model()+"-materials.nrrd");
    $("volume-dialog").close();
  } catch (error) {$("volume-size").textContent = error.message;}
  finally {$("save-volume").disabled = false;}
};
new ResizeObserver(redraw).observe(map);
lightMap();
updateTools();
const query = new URLSearchParams(location.search);
mountProjectStudio({ legacyRecipe: () => recipe, download });
const firstModel = query.get("model");
panel(firstModel ? "sculpt" : "story");
artist.start(query.get("motif")).then(initial => {
  if (firstModel) openModel(firstModel);
  else load(initial,-1,false,-1,true);
}).catch(error=>status(error.message));
function showCut() {
  const index = cell(data, point);
  section($("cut-image"), data, index, Number($("cut-span").value));
  const row = Math.floor(index / data.width);
  $("cut-readout").textContent = "Z " + Math.round(data.origin[1] + (row + 0.5) * data.pitch) + " m · Pas " + data.pitch.toLocaleString("fr", {
    maximumFractionDigits: 1
  }) + " m";
}
$("cut").onclick = () => {
  $("cut-span").value = focus >= 0 ? "400" : "0";
  const visible = data.places.filter(p => cell(data, [p.x, p.z]) >= 0);
  $("section-site").replaceChildren(option("Point de mesure", -1), ...visible.map((p, i) => option(p.name, i)));
  $("section-site").onchange = e => {
    const i = Number(e.target.value);
    point = i < 0 ? original : [visible[i].x, visible[i].z];
    if (i >= 0 && focus >= 0) $("cut-span").value = "160";
    redraw();
    showCut();
  };
  const original = [...point];
  showCut();
  $("section-dialog").showModal();
};
$("close-cut").onclick = () => $("section-dialog").close();
$("cut-span").onchange = showCut;
