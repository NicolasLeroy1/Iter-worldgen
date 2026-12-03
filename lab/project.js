import { mapNavigation } from "./map-navigation.js";
import { projectViews } from "./project-views.js";
import { voxelSection, readVoxels } from "./voxels.js";
import { featureMaskForm, slopeAtCell } from "./terrain-masks.js";
import { artControls } from "./brushes.js";
import { recover, remember } from "./recovery.js";
import { cell, draw, growthLayers, layerReading, paint, roadAt, section, settlementReading, structureAt, unpack } from "./map.js";
import { directed, operations, processFigures } from "./sculpt.js";
import {
  createBranch,
  createHistory,
  createThrottledSaver,
  commitState,
  currentBranch,
  listBranches,
  redoState,
  removeInfluence,
  switchBranch,
  toggleInfluenceMute,
  undoState,
  upsertInfluence,
} from "./ui/state.js";
import {
  cancelJob,
  fetchJobSurfaceMesh,
  fetchJobTreeMesh,
  jsonPost,
  runJob as apiRunJob,
  successful,
} from "./ui/api.js";
import { renderInfluenceLanes, renderSequencer } from "./ui/timeline.js";
import { mountDock } from "./ui/dock.js";
import {
  COUPLED_INFLUENCE_KINDS,
  DERIVED_FIELDS,
  populateCategorizedSelect,
  populateInfluenceForm,
  readInfluenceForm,
  renderDiagnostics,
  syncInfluenceFieldVisibility,
} from "./ui/inspector.js";

const get = id => document.getElementById("project-" + id);
const format = "iter-worldgen-project";
const precision = new Intl.NumberFormat("fr", { maximumFractionDigits: 1 });
const soundingMetres = new Intl.NumberFormat("fr", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

function berthReading(settlements, [x, z]) {
  const berths = settlements?.berths;
  if (!berths?.length) return "";
  let closest, distance = Infinity;
  for (const berth of berths) {
    const mooring = berth.approach[0];
    if (!mooring) continue;
    const metres = Math.hypot(mooring[0] - x, mooring[1] - z);
    if (metres < distance) { closest = berth; distance = metres; }
  }
  const open = berths.filter(b => b.navigable).length;
  let text = " · Accès portuaires ouverts " + open + "/" + berths.length;
  if (!closest) return text;
  const vessel = settlements.structures.find(s => s.id === closest.vessel_id);
  const name = vessel?.kind === "cargo_boat" ? "Navire marchand" : "Bateau de pêche";
  text += " · " + name + " le plus proche · accès " + (closest.navigable ? "ouvert" : "fermé")
    + " · Profondeur minimale " + soundingMetres.format(closest.depth_m) + " m"
    + " · Tirant d’eau " + soundingMetres.format(closest.draft_m) + " m";
  if (!closest.navigable) {
    const pier = settlements.structures.find(s => s.id === closest.pier_id);
    if (pier?.damage > 0) text += " · Ponton endommagé à " + Math.round(100*pier.damage) + " %";
    if (vessel?.damage > 0) text += " · Coque endommagée à " + Math.round(100*vessel.damage) + " %";
  }
  return text;
}
const whole = new Intl.NumberFormat("fr", { maximumFractionDigits: 0 });
const weatherKinds = new Set(["rain", "ash"]);
const globalKinds = new Set(["talus", "runoff", "wind"]);
const palette = {
  ...operations,
  rain: ["Pluie dirigée", "Une source de pluie modifie l’apport d’eau pour les opérations suivantes."],
  ash: ["Retombée de cendres", "Le vent transporte les cendres et les dépose au sol à ce cycle."],
  excavate: ["Excavation", "Le front avance de la source vers l’extrémité. La roche retirée en profondeur rejoint le bilan des déblais."]
};
const materials = {
  loam: ["Limon", 0.20], sand: ["Sable", 0.10], clay: ["Argile", 0.34],
  peat: ["Tourbe", 0.18], gravel: ["Gravier", 0.42], chalk: ["Craie", 0.55],
  basalt: ["Basalte", 0.92], mudstone: ["Argilite", 0.38], sandstone: ["Grès", 0.78],
  sea_ice: ["Glace de mer", 0.38], ash_loam: ["Limon cendreux", 0.24]
};

function baseCycles(project) {
  const operationCycles = (project.recipe.passes || []).reduce((total, pass) => total + pass.cycles, 0);
  return Math.max(operationCycles, ...project.events.map(event => event.cycle + (event.kind === "excavate" ? event.duration || 1 : 0)));
}

function duration(process) {
  if (weatherKinds.has(process.kind)) return 1;
  return process.cycles ?? process.duration ?? 1;
}

function totalCycles(project) {
  const infEnd = (project.influences || []).map(inf => inf.end_tick || 0);
  return Math.max(
    baseCycles(project) + project.strokes.reduce((total, stroke) => total + duration(stroke.process), 0),
    project.total_cycles ?? 0,
    ...infEnd,
  );
}

// Each insertion addresses the timeline as it stood when that stroke was recorded.
// Keep later strokes attached to the preceding surviving tick when the recipe is edited.
function retimeStrokes(previous, next) {
  if (!next.strokes.length) return;
  const baseTicks = document => {
    const ticks = [];
    for (const pass of document.recipe.passes || []) {
      for (let i = 0; i < Math.min(256, pass.cycles); i++) ticks.push(pass.id + "/" + i);
    }
    const total = Math.min(512, baseCycles(document));
    while (ticks.length < total) ticks.push("idle/" + ticks.length);
    return ticks;
  };
  const insert = (ticks, stroke) => ticks.splice(stroke.at, 0,
    ...Array.from({ length: duration(stroke.process) }, (_, index) => stroke.id + "/" + index));
  const oldTicks = baseTicks(previous);
  const before = new Map();
  for (const stroke of previous.strokes) {
    before.set(stroke.id, oldTicks.slice(0, stroke.at));
    insert(oldTicks, stroke);
  }
  const newTicks = baseTicks(next);
  next.strokes = next.strokes.map(stroke => {
    const anchor = before.get(stroke.id)?.findLast(tick => newTicks.includes(tick));
    const at = anchor ? newTicks.indexOf(anchor) + 1 : 0;
    const adjusted = { ...stroke, at };
    insert(newTicks, adjusted);
    return adjusted;
  });
}

function grid(project) {
  const { recipe, substrate } = project;
  const massif = recipe.model === "massif";
  const width = recipe.width ?? 193;
  const height = recipe.height ?? (massif ? 193 : 129);
  const pitch = recipe.pitch ?? (massif ? 32 : 12);
  return { width, height, pitch, origin: substrate?.origin ?? [-width * pitch / 2, -height * pitch / 2] };
}

function bytes(value) {
  return Uint8Array.from(atob(value), character => character.charCodeAt(0));
}

function encoded(values) {
  let binary = "";
  for (let offset = 0; offset < values.length; offset += 16384) {
    binary += String.fromCharCode(...values.subarray(offset, offset + 16384));
  }
  return btoa(binary);
}

function identifier() {
  const data = crypto.getRandomValues(new Uint8Array(12));
  return Array.from(data, byte => byte.toString(16).padStart(2, "0")).join("");
}

function normalize(project) {
  const source = structuredClone(project);
  if (source.format !== format || (source.revision !== 1 && source.revision !== 2) || !source.recipe || typeof source.recipe !== "object") {
    throw Error("Projet Iter Worldgen attendu.");
  }
  source.events ??= [];
  source.strokes ??= [];
  source.influences ??= [];
  source.masks ??= {};
  source.view ??= {};
  if (!Array.isArray(source.events) || source.events.some(event =>
    !event || !(weatherKinds.has(event.kind) || event.kind === "excavate") || !Number.isInteger(event.cycle))) {
    throw Error("Les événements du projet sont invalides.");
  }
  if (source.recipe.passes != null && (!Array.isArray(source.recipe.passes) ||
    source.recipe.passes.some(pass => !Object.hasOwn(operations, pass?.kind)))) {
    throw Error("Les opérations du projet sont invalides.");
  }
  const ids = new Set();
  if (!Array.isArray(source.strokes) || source.strokes.length > 128 || source.strokes.some(stamp =>
    !Number.isInteger(stamp?.at) || stamp.at < 0 || stamp.at > 512 || !Object.hasOwn(palette, stamp.process?.kind)
    || !Number.isInteger(duration(stamp.process)) || duration(stamp.process) < 1 || duration(stamp.process) > 256)) {
    throw Error("Les gestes du projet sont invalides.");
  }
  for (const entry of [...(source.recipe.events || []), ...(source.recipe.passes || []), ...source.events, ...source.strokes, ...source.influences]) {
    if (typeof entry.id !== "string" || !entry.id || ids.has(entry.id)) entry.id = identifier();
    ids.add(entry.id);
  }
  return source;
}

function fromRecipe(recipe) {
  return {
    format, revision: 1,
    recipe: recipe ?? { model: "workbench", revision: 1, title: "Nouveau projet", variation: 824719, width: 513, height: 513, pitch: 4, substrate: 2, passes: [] },
    events: [], masks: {}, view: { cycles: -1, focus: -1, layer: "relief" }
  };
}

function sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms));
}

function defaultDownload(blob, filename) {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function button(label, action, title = label) {
  const element = document.createElement("button");
  element.type = "button";
  element.textContent = label;
  element.title = title;
  element.setAttribute("aria-label", title);
  element.addEventListener("click", action);
  return element;
}

function slug(title) {
  return (title || "terrain").normalize("NFD").replace(/[\u0300-\u036f]/g, "")
    .toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "terrain";
}

export function mountProjectStudio({ legacyRecipe = () => null, download = defaultDownload } = {}) {
  const workspace = get("workspace");
  const map = get("map");
  const form = get("event-form");
  const eventFields = form.elements;
  const influenceForm = get("influence-form");
  const art = artControls(get("art"), eventFields.bearing);
  const compareForm = get("compare-form");
  const terrainFields = get("terrain-form").elements;
  const heightFields = get("height-form").elements;
  const materialFields = get("material-form").elements;
  const motifForm = get("motif-form");
  const motifFields = motifForm.elements;
  const scenes = new Map();
  const motifs = new Map();
  const rigs = new Map();
  let project, rawSurvey, survey, raster, comparison, viewport, orbitSurvey, orbitMesh, pendingViewport, currentScene;
  let activeTab = "events", activeView = "map", point = [0, 0], currentCycle = -1;
  let historyState = null, selected = null, selectedInfluence = null, placing = null, stroke, hover;
  let renderJob, exportJob, sampleTimer, drawFrame, playTimer = null, operationToken = 0;
  let busyWithFile = false, validProject = false, active = true, needsSample = true;
  let pendingCamera, voxelDisplay, displayedOrbitMode, sectionRange, displayedSectionRange;
  let sectionFocus, sectionGeometry;
  let sceneCatalog;
  let motifCatalog;
  let rigCatalog;
  let activeMaskImage = null;
  let latestSequence = [];
  let validity = 0;
  let mode = "step", brushArmed = false;

  const eventEntries = Object.entries(palette).map(([kind, [label]]) => [kind, label]);
  const influenceEntries = [
    ...eventEntries,
    ...Object.entries(COUPLED_INFLUENCE_KINDS),
  ];
  populateCategorizedSelect(eventFields.kind, eventEntries);
  populateCategorizedSelect(influenceForm.elements.kind, influenceEntries);
  for (const [value, label] of DERIVED_FIELDS) influenceForm.elements.field_name.add(new Option(label, value));
  for (const [name, [label]] of Object.entries(materials)) materialFields.material.add(new Option(label, name));
  syncInfluenceFieldVisibility(influenceForm);

  function message(value) {
    get("status").textContent = value;
    get("status").hidden = !value;
  }

  function paintSoon() {
    if (!drawFrame) drawFrame = requestAnimationFrame(() => {
      drawFrame = 0;
      redraw();
    });
  }

  const viewSaver = createThrottledSaver(
    (snapshot, scene) => remember(snapshot, scene),
    350,
    () => {
      if (active) message("Récupération automatique indisponible. Enregistrez le projet pour le conserver.");
    },
  );
  window.addEventListener("pagehide", () => viewSaver.flush());

  function autosave(immediate = true) {
    if (immediate) {
      viewSaver.cancel();
      const snapshot = project;
      remember(snapshot, currentScene).catch(() => {
        if (project === snapshot && active) message("Récupération automatique indisponible. Enregistrez le projet pour le conserver.");
      });
    } else {
      viewSaver.schedule(project, currentScene);
    }
  }

  function updateView(updates) {
    if ("cycles" in updates) clearSection();
    project = { ...project, view: { ...project.view, ...updates } };
    if (historyState) {
      currentBranch(historyState).current.project = structuredClone(project);
    }
    autosave(!("cycles" in updates) || Object.keys(updates).length > 1);
  }

  const maskSelection = featureMaskForm(get("mask-features"), {
    read: bytes, repaint: paintSoon,
    requestSurvey() {
      get("preview").checked = false;
      setView("map");
      queueSample();
    },
    apply(values, source) {
      const current = maskSource();
      if (!current.enabled || !current.survey || current.survey !== source.survey ||
          current.kind !== source.kind || current.original !== source.original) {
        syncMasks();
        return;
      }
      get("mask-tool").value = "paint";
      commit({ ...project, masks: { ...project.masks, [source.kind]: encoded(values) } });
    }
  });

  function maskSource() {
    const kind = get("mask-kind").value;
    const enabled = active && activeTab === "masks" && get("mask-tool").value === "features";
    const shape = enabled && project ? grid(project) : null;
    const exact = shape && canStamp() && survey?.width === shape.width && survey.height === shape.height;
    return { enabled, kind, cycle: enabled && project ? selectedCycle() : 0, survey: exact ? survey : null,
      original: enabled ? project?.masks?.[kind] : null, busy: Boolean(renderJob || busyWithFile) };
  }

  function syncMasks() {
    const source = maskSource();
    get("mask-clear").disabled = !project?.masks?.[source.kind] || busyWithFile;
    const importForm = get("mask-import");
    importForm.elements.file.disabled = importForm.elements.apply.disabled = !project || busyWithFile;
    if (project) {
      const { width, height } = grid(project);
      get("mask-format").textContent = `PNG 8/16 bits ou EXR linéaire de 0 à 1 · ${width} × ${height} pixels · nord en haut.`;
    }
    get("mask-brush").hidden = source.enabled;
    get("mask-stamp").hidden = source.kind !== "influence";
    if (source.enabled) {
      get("stroke-help").textContent = (source.kind === "protection"
        ? "En or, la surface qui sera protégée."
        : "En vert, la zone où les processus seront actifs. La transition adoucit les bords de la sélection.") +
        " Appliquer fige ce masque pour toute la simulation.";
    } else {
      get("stroke-help").textContent = source.kind === "influence"
        ? "Le pinceau atténue les processus. La gomme rétablit leur intensité."
        : "Tracez sur la carte pour protéger le terrain.";
    }
    maskSelection.sync(source);
  }

  function refreshActions() {
    review.sync();
    syncMasks();
    const activeBranch = historyState ? currentBranch(historyState) : null;
    get("undo").disabled = !(activeBranch && activeBranch.entries.length > 0);
    get("redo").disabled = !(activeBranch && activeBranch.redo.length > 0);
    get("save").disabled = !project || busyWithFile;
    get("export").disabled = !project || Boolean(exportJob) || busyWithFile;
    get("cancel").hidden = !renderJob && !exportJob;
    get("open").disabled = busyWithFile;
    get("run-pipeline").disabled = !project || busyWithFile || Boolean(renderJob?.fullPipeline);
    get("download-recipe").disabled = !project || busyWithFile;
    get("event-submit").disabled = mode === "step" ? !canStamp() : !project || project.recipe.passes == null;
    const dot = get("status-dot");
    if (dot) dot.classList.toggle("is-busy", Boolean(renderJob || exportJob || busyWithFile));
  }

  function canStamp(importingPasses = false) {
    return active && project && validProject && !needsSample && !rawSurvey?.preview && !comparison &&
      currentCycle >= 0 && !renderJob && (!busyWithFile || importingPasses) && currentCycle === selectedCycle();
  }

  function selectedCycle() {
    const total = totalCycles(project);
    const cycle = project.view.cycles ?? -1;
    return cycle < 0 ? total : Math.min(total, cycle);
  }

  function setBrush(armed) {
    brushArmed = armed;
    get("brush").setAttribute("aria-pressed", String(armed));
    get("brush-hint").hidden = !armed;
    if (armed) {
      mapNav.setPan(false);
      setPlacing(false);
      setView("map");
      if (get("preview").checked || comparison || needsSample && !renderJob) {
        get("preview").checked = false;
        queueSample();
      }
    }
    paintSoon();
  }

  function switchMode(nextMode) {
    if (nextMode === mode) return;
    clearTimeout(sampleTimer);
    cancel(renderJob);
    renderJob = undefined;
    setBrush(false);
    mode = nextMode;
    get("mode-step").setAttribute("aria-pressed", String(mode === "step"));
    get("mode-pipeline").setAttribute("aria-pressed", String(mode === "pipeline"));
    get("run-pipeline").hidden = get("download-recipe").hidden = mode !== "pipeline";
    get("brush").hidden = mode !== "step";
    get("new-event").textContent = mode === "step" ? "Nouveau geste" : "Ajouter une opération";
    get("motif-append").textContent = mode === "step" ? "Appliquer le motif au cycle affiché" : "Ajouter le motif à la recette";
    setPlacing(false);
    listEvents();
    eventForm(findSelected());
    refreshActions();
    if (mode === "step" && (needsSample || !validProject || rawSurvey?.preview || currentCycle !== selectedCycle())) {
      get("preview").checked = false;
      queueSample();
    } else {
      message(mode === "pipeline" && needsSample ? "La recette est prête à être exécutée." : "");
    }
  }

  const cancel = cancelJob;
  const runJob = apiRunJob;

  function labelCycle() {
    const total = totalCycles(project);
    const cycles = project.view.cycles ?? -1;
    const requested = cycles < 0 ? total : Math.min(cycles, total);
    const shown = currentCycle >= 0 && currentCycle !== requested ? " · affiché " + currentCycle : "";
    get("playhead").max = total;
    get("playhead").value = requested;
    get("playhead").disabled = total === 0;
    for (const id of ["play", "step-1", "step-5", "step-back", "step-start"]) {
      if (get(id)) get(id).disabled = total === 0;
    }
    get("cycle").textContent = requested + " / " + total + shown;
    compareForm.elements.start.max = requested;
    if (compareForm.elements.start.valueAsNumber > requested) compareForm.elements.start.value = requested;
    updateViewportHud();
    syncSequencer();
  }

  let voxelFrame, voxelRequest=0;
  const clearSection = voxelSection(get("voxel-form"), () => ({
    project, cycles:selectedCycle(), shape:grid(project), point,
    elevation:survey && cell(survey,point)>=0 ? survey.elevation[cell(survey,point)] : 0
  }), commit, frame => {voxelFrame=frame; setView("voxels");});

  const mapNavigationControls = {
    in:get("map-in"), out:get("map-out"), pan:get("map-pan"), fit:get("map-fit"),
  };
  const mapNav = mapNavigation(map, mapNavigationControls, {
    survey:() => survey, redraw:paintSoon, frameBrush,
    leaveBrush() { hover=undefined; setPlacing(false); setBrush(false); },
  });
  function reviewReady() {
    if (!active || !survey || needsSample || rawSurvey?.preview || comparison || renderJob || currentCycle!==selectedCycle()) return false;
    if (activeView==="section" && survey.settlements)
      return sectionGeometry?.source===rawSurvey && sectionGeometry.z===point[1] && Boolean(sectionGeometry.vertices);
    if (activeView==="voxels") return voxelDisplay?.cycle===currentCycle && voxelDisplay.revision===validity;
    if (activeView==="3d" || activeView==="caves") return displayedOrbitMode===activeView && orbitSurvey===rawSurvey && !pendingCamera;
    return true;
  }
  function applyCamera() {
    if (pendingCamera && pendingCamera.mode===activeView && currentCycle===selectedCycle()) {
      viewport.restoreCamera(pendingCamera.pose);
      pendingCamera=undefined;
    }
  }
  function captureView() {
    const view={mode:activeView, cycle:currentCycle, point:[...point], layer:get("layer").value};
    if (activeView==="map") {
      const f=mapNav.transform();
      view.map={center:f.center,zoom:f.zoom};
    } else if (activeView==="section") {
      redraw();
      view.elevation_range=[...displayedSectionRange];
      if (sectionFocus?.center.every((v,i) => v === point[i])) view.span_m = sectionFocus.span;
    } else {
      view.camera=viewport.camera();
      if (activeView==="voxels") view.tile={center:[...voxelDisplay.center],pitch:voxelDisplay.pitch};
    }
    return view;
  }
  function recallView(view, withCycle) {
    if (cell(grid(project),view.point)<0) throw Error("Ce cadrage se trouve hors de l’emprise actuelle.");
    setPlacing(false); setBrush(false);
    if (activeTab==="masks" && view.mode!=="map") selectTab("events");
    point=[...view.point];
    if (view.mode === "map") mapNav.restore(view.map);
    if (view.mode === "section") restoreSection(view);
    if (view.mode === "voxels") {
      voxelFrame=structuredClone(view.tile);
      const fields=get("voxel-form").elements;
      [fields.cx.value,fields.cy.value,fields.cz.value]=voxelFrame.center;
      fields.step.value=voxelFrame.pitch;
    }
    const cycle=withCycle ? Math.min(view.cycle,totalCycles(project)) : selectedCycle();
    const resample=needsSample || currentCycle!==cycle || Boolean(renderJob) || rawSurvey?.preview;
    comparison=undefined;
    get("preview").checked=false;
    const layer = [...get("layer").options].some(o => o.value===view.layer) ? view.layer : "relief";
    updateView({cycles:cycle,layer});
    get("layer").value=layer;
    labelCycle(); paintLayer();
    setView(view.mode);
    pendingCamera=view.camera && {mode:view.mode,pose:view.camera};
    if (resample) queueSample(0);
    else if (view.camera && view.mode!=="voxels" && orbitSurvey===rawSurvey) applyCamera();
  }
  const review = projectViews({
    bookmarks:() => project?.view.bookmarks ?? [],
    save:bookmarks => updateView({bookmarks}),
    ready:reviewReady, read:captureView, recall:recallView,
    needsSurvey:() => active && project && !renderJob && (needsSample || !survey || rawSurvey?.preview || comparison || currentCycle!==selectedCycle()),
    requestSurvey:() => {get("preview").checked=false; queueSample();},
    hold:view => {if (view.mode==="section") restoreSection(view);},
    capture:() => {
      redraw();
      if (activeView==="map") return map;
      if (activeView==="section") return get("cut");
      return viewport.capture();
    },
    download, filename:() => slug(project.recipe.title),
  });

  function setSectionRange(range) {
    sectionRange=range;
    get("section-fit").hidden=activeView!=="section" || !range;
    paintSoon();
  }
  function restoreSection(view) {
    sectionFocus = view.span_m > 0 ? {center:[...view.point], span:view.span_m} : undefined;
    setSectionRange(view.elevation_range);
  }
  get("section-fit").onclick=() => setSectionRange();

  function sectionFeature() {
    const selected = survey && structureAt(survey,point);
    if (selected?.grading || selected?.kind==="refuge") return selected;
    const crossing=survey && roadAt(survey,point);
    if (crossing) return crossing;
    let nearest, distance = Infinity;
    for (const structure of survey?.settlements?.structures ?? []) {
      if (structure.kind !== "refuge") continue;
      const metres = Math.hypot(structure.x-point[0], structure.z-point[1]);
      if (metres < distance) { nearest = structure; distance = metres; }
    }
    return nearest;
  }
  get("refuge-cut").onclick = () => {
    if (sectionGeometry?.error) sectionGeometry = undefined;
    if (activeView === "section" && sectionFocus?.center.every((v,i) => v === point[i])) {
      sectionFocus = undefined;
      setSectionRange();
      return;
    }
    const lot = sectionFeature();
    if (!lot) return;
    const center = [lot.x, lot.z];
    if (lot.route) {
      sectionFocus={center,span:Math.max(survey.pitch*5,lot.route.width_m*8)};
      setPoint(center);
      setSectionRange([lot.y-4,lot.y+4]);
      setView("section");
      return;
    }
    const cave = lot.kind === "refuge";
    const levels = lot.grading?.targets?.length ? lot.grading.targets : [lot.base_m];
    sectionFocus = {center, span: Math.max(survey.pitch*5, (cave ? 10 : 2)*Math.max(lot.width_m,lot.length_m))};
    setPoint(center);
    setSectionRange(cave ? [lot.base_m - 4, lot.base_m + Math.max(12,lot.height_m*4)] :
      [Math.min(...levels)-3, Math.max(...levels)+lot.height_m+3]);
    setView("section");
  };

  function sectionVertices() {
    if (!survey.settlements) return;
    const source = rawSurvey;
    const z = point[1];
    if (sectionGeometry?.source !== source || sectionGeometry.z !== z) {
      const {structures = [], routes = [], berths} = source.settlements;
      const lots = structures.filter(b => Math.abs(b.z-z) <= Math.hypot(b.width_m,b.length_m)*.5);
      const paths = routes.filter(r => r.points.some(p => p[2] <= z+r.width_m) &&
                                       r.points.some(p => p[2] >= z-r.width_m));
      const request = sectionGeometry = {source, z};
      if (!lots.length && !paths.length) {
        request.vertices = new Float32Array();
        return request.vertices;
      }
      surfaceGeometry(source, {structures:lots, routes:paths, berths}).then(vertices => {
        if (sectionGeometry !== request) return;
        request.vertices = vertices;
        paintSoon();
        review.sync();
      }).catch(error => {
        if (sectionGeometry === request) {
          request.error = true;
          message(error.message);
        }
      });
    }
    return sectionGeometry.vertices;
  }

  async function surfaceGeometry(frame, settlements, minerals) {
    const {width,height,pitch,origin,elevation,terrain_detail,budgets,strokes_applied} = frame;
    const response = await successful(await fetch("/api/v2/surface-mesh", {
      method:"POST", headers:{"Content-Type":"application/json"},
      body:JSON.stringify({width,height,pitch,origin,elevation,terrain_detail,budgets,strokes_applied,settlements,minerals})
    }));
    return new Float32Array(await response.arrayBuffer());
  }

  function showSurvey(result, expectedCycle) {
    rawSurvey = result;
    survey = unpack({ ...result });
    if (project.recipe.passes == null && Array.isArray(result.recipe?.passes) && !result.preview) {
      project = normalize({ ...project, recipe: { ...project.recipe, passes: result.recipe.passes } });
      autosave();
      listEvents();
      eventForm(findSelected());
    }
    currentCycle = result.cycle ?? expectedCycle;
    if (cell(survey, point) < 0) point = survey.origin.map((start, axis) => start + (axis ? survey.height : survey.width) * survey.pitch * 0.5);
    paintLayer();
    if (["3d","caves","voxels"].includes(activeView)) updateOrbit();
    labelCycle();
  }

  function renderBody(kind, extra = {}) {
    return { kind, project, cycles: project.view.cycles ?? -1, ...extra };
  }

  function invalidateSurvey() {
    clearTimeout(sampleTimer);
    cancel(renderJob);
    renderJob = undefined;
    if (comparison) {
      comparison = undefined;
      paintLayer();
    }
    needsSample = true;
    showBudget();
    refreshActions();
  }

  function queueSample(delay = 0, options = {}) {
    invalidateSurvey();
    sampleTimer = setTimeout(() => runSample(options), delay);
  }

  async function runSample({ fullPipeline = false, initial = false } = {}) {
    if (!project || !active) return;
    const job = { fullPipeline };
    renderJob = job;
    const version = validity;
    const preview = !fullPipeline && !initial && project.recipe.passes != null && get("preview").checked;
    const payload = renderBody("simulate", { preview });
    if (fullPipeline) payload.cycles = -1;
    if (initial) payload.cycles = 0;
    const target = payload.cycles < 0 ? totalCycles(payload.project) : payload.cycles;
    message(fullPipeline ? "Exécution de la recette…" : "Calcul du terrain…");
    refreshActions();
    try {
      const response = await runJob(job, payload, value => {
        if (job === renderJob && Number.isFinite(value)) message("Calcul du terrain · " + whole.format(value) + " %");
      });
      if (!response || job !== renderJob) return;
      const result = await response.json();
      if (job !== renderJob) return;
      const current = result.survey ?? result;
      if (!current.preview && job.id) current._jobId = job.id;
      if (fullPipeline) updateView({ cycles: -1 });
      showSurvey(current, target);
      syncInfluences();
      needsSample = false;
      showBudget();
      if (version === validity && !current.preview) {
        validProject = true;
      }
      message(fullPipeline ? "Recette simulée jusqu’au cycle " + currentCycle + "."
        : current.preview ? "Aperçu basse résolution. Désactivez-le pour appliquer un geste." : "");
    } catch (error) {
      if (job === renderJob && !job.canceled) message(error.message);
    } finally {
      if (job === renderJob) renderJob = undefined;
      refreshActions();
    }
  }

  const TAB_TITLES = {
    events: "Inspecteur · Séquence",
    influences: "Inspecteur · Influence",
    masks: "Inspecteur · Masque",
    terrain: "Inspecteur · Matière & Voxels",
    scenes: "Inspecteur · Scène",
  };

  function updateViewportHud() {
    const hud = get("viewport-hud");
    if (!hud || !project) return;
    const viewLabels = { map: "Carte 2D", "3d": "Relief 3D", caves: "Cavités", voxels: "Voxels", section: "Coupe" };
    const layer = get("layer")?.selectedOptions?.[0]?.textContent || "Relief";
    const cycleLabel = currentCycle >= 0 ? `Cycle ${currentCycle}` : `Cycle ${selectedCycle()}`;
    const preview = get("preview")?.checked ? " · Aperçu" : "";
    hud.textContent = `${viewLabels[activeView] || activeView} · ${layer} · ${cycleLabel}${preview}`;
  }

  function selectTab(name) {
    if (stroke) endStroke(false);
    activeTab = name;
    hover = undefined;
    for (const control of workspace.querySelectorAll("[data-project-tab]")) {
      const selectedTab = control.dataset.projectTab === name;
      control.setAttribute("aria-pressed", String(selectedTab));
      get(control.dataset.projectTab).hidden = !selectedTab;
    }
    for (const pane of workspace.querySelectorAll("[data-inspector-tab]")) {
      pane.hidden = pane.dataset.inspectorTab !== name;
    }
    const titleEl = get("inspector-title");
    if (titleEl) titleEl.textContent = TAB_TITLES[name] || "Inspecteur";
    if (name !== "events") {
      setPlacing(false);
      setBrush(false);
    }
    if (name === "masks") {mapNav.setPan(false); setView("map");}
    syncMasks();
    if (name === "scenes") loadScenes();
    if (name === "influences") loadRigs().catch(() => {});
    paintSoon();
  }

  async function setView(name) {
    activeView = name;
    pendingCamera=undefined;
    if (name==="voxels") voxelDisplay=undefined;
    get("section-fit").hidden=name!=="section" || !sectionRange;
    get("map-nav").hidden = name !== "map";
    review.sync();
    for (const control of workspace.querySelectorAll("[data-project-view]")) {
      control.setAttribute("aria-pressed", String(control.dataset.projectView === name));
    }
    const orbit = ["3d","caves","voxels"].includes(name);
    map.hidden = name !== "map";
    get("orbit").hidden = !orbit;
    if (get("clip-wrap")) get("clip-wrap").hidden = !["3d", "caves"].includes(name);
    get("frame-brush").hidden = !["map","3d","caves"].includes(name);
    get("cut").hidden = name !== "section";
    get("orbit-status").hidden = true;
    updateViewportHud();
    if (orbit) {
      try {
        pendingViewport ??= import("./terrain3d.js").then(({ createTerrainViewport }) => createTerrainViewport(get("orbit")));
        viewport = await pendingViewport;
        if (!["3d", "caves","voxels"].includes(activeView)) return;
        updateOrbit();
        syncOrbitGizmo();
        viewport.resize();
      } catch {
        if (!["3d", "caves","voxels"].includes(activeView)) return;
        get("orbit-status").textContent = "La vue 3D nécessite WebGL 2. La carte et la coupe restent disponibles.";
        get("orbit-status").hidden = false;
      }
    }
    paintSoon();
  }

  async function updateVoxelOrbit() {
    const status=get("orbit-status"), ticket=++voxelRequest, doc=project, revision=validity;
    voxelDisplay=undefined; review.sync();
    const i=survey ? cell(survey,point) : -1;
    const landmark=rawSurvey?.plants?.find(p => p.cell===i && p.joints);
    const pitch=voxelFrame?.pitch || Math.max(grid(project).pitch,(landmark?.height || 0)/66,(landmark?.radius || 0)/38);
    const altitude=(i>=0 ? survey.elevation[i] : 0)+.42*(landmark?.height || 0);
    const [x,y,z]=voxelFrame?.center || [point[0],altitude,point[1]];
    const size=[81,81,41], cycles=selectedCycle();
    status.hidden=false; status.textContent="Lecture du bloc de voxels…";
    orbitSurvey=undefined;
    try {
      const window={origin:[x-40*pitch,y-40*pitch,z-40*pitch],size,pitch};
      const data=await readVoxels(doc,cycles,window);
      if (ticket!==voxelRequest || activeView!=="voxels" || validity!==revision || selectedCycle()!==cycles) return;
      const faces=viewport.setVoxelTile(data,size,window);
      voxelDisplay={cycle:cycles,revision,center:[x,y,z],pitch};
      applyCamera(); review.sync();
      status.textContent=faces ? "Cycle "+cycles+" · pas "+pitch+" m · "+faces.toLocaleString("fr")+" faces" : "Le bloc contient uniquement de l’air.";
    } catch (error) {
      if (ticket===voxelRequest && activeView==="voxels") status.textContent=error.message;
    }
  }

  let plantMeshes;
  async function updateOrbit() {
    if (!viewport) return;
    if (activeView==="voxels") return updateVoxelOrbit();
    const caves = activeView === "caves";
    viewport.setMode(caves ? "caves" : "surface");
    const current = rawSurvey;
    try {
      if (current && current !== orbitSurvey) {
        if (current.plants?.length && !plantMeshes) {
          plantMeshes = fetch("/api/v2/plant-meshes").then(successful).then(r => r.json())
            .then(shapes => Object.fromEntries(Object.entries(shapes).map(([name, raw]) =>
              [name, new Float32Array(bytes(raw).buffer)]))).catch(error => { plantMeshes = undefined; throw error; });
        }
        const shapes = current.plants?.length ? {...await plantMeshes} : {};
        for (const tree of (current.plants || []).filter(p => p.joints)) {
          if (current !== rawSurvey) return;
          const treeKey = tree.id ? "tree-"+tree.id : "tree-cell-"+tree.cell;
          if (current._jobId && tree.id && !current.preview) {
            try {
              shapes[treeKey] = await fetchJobTreeMesh(current._jobId, tree.id);
              continue;
            } catch {}
          }
          const response = await successful(await fetch("/api/v2/tree-mesh", {
            method:"POST", headers:{"Content-Type":"application/json"}, body:JSON.stringify(tree)
          }));
          shapes[treeKey] = new Float32Array(await response.arrayBuffer());
        }
        if (current !== rawSurvey || activeView !== (caves ? "caves" : "3d")) return;
        let surface;
        if (current.settlements || current.minerals?.triangles?.length) {
          if (current._jobId && !current.preview) {
            try {
              surface = await fetchJobSurfaceMesh(current._jobId);
            } catch {
              surface = await surfaceGeometry(current, current.settlements, current.minerals);
            }
          } else {
            surface = await surfaceGeometry(current, current.settlements, current.minerals);
          }
          if (current!==rawSurvey || activeView!==(caves ? "caves" : "3d")) return;
        }
        orbitMesh = viewport.setSurvey(current, shapes, surface);
        orbitSurvey = current;
        syncOrbitGizmo();
      }
      if (orbitSurvey===rawSurvey && current) {
        displayedOrbitMode=caves ? "caves" : "3d";
        applyCamera();
        review.sync();
      }
      get("orbit-status").textContent = "Ce cycle ne contient aucune cavité ni racine structurale.";
      get("orbit-status").hidden = !caves || Boolean(orbitMesh?.hasCaves || orbitMesh?.hasRoots);
    } catch (error) {
      if (current !== rawSurvey) return;
      get("orbit-status").textContent = error.message;
      get("orbit-status").hidden = false;
    }
  }

  function overlayMask() {
    const kind = get("mask-kind").value;
    const shape = grid(project);
    const value = project.masks[kind];
    const feature = maskSelection.values();
    const buffer = get("mask-tool").value === "features" ? feature : stroke?.kind === kind ? stroke.values : value;
    if (!buffer) return;
    if (!activeMaskImage || activeMaskImage.buffer !== buffer || stroke) {
      const image = document.createElement("canvas");
      image.width = shape.width;
      image.height = shape.height;
      const context = image.getContext("2d");
      const pixels = context.createImageData(shape.width, shape.height);
      const source = typeof buffer === "string" ? bytes(buffer) : buffer;
      const color = kind === "protection" ? [245, 180, 59] : feature ? [81, 200, 125] : [187, 105, 226];
      for (let i = 0; i < source.length; i++) {
        const opacity = kind === "protection" ? (source[i] ? 112 : 0) :
          (feature ? source[i] : 255 - source[i]) * 0.48;
        const offset = i * 4;
        pixels.data[offset] = color[0];
        pixels.data[offset + 1] = color[1];
        pixels.data[offset + 2] = color[2];
        pixels.data[offset + 3] = opacity;
      }
      context.putImageData(pixels, 0, 0);
      activeMaskImage = { buffer, image };
    }
    const position = mapNav.transform();
    const [left, top] = position.point(...shape.origin);
    map.getContext("2d").drawImage(activeMaskImage.image, left, top,
      shape.width * shape.pitch * position.ppm, shape.height * shape.pitch * position.ppm);
  }

  function redraw() {
    if (!survey || !raster || !active) return;
    const index = cell(survey, point);
    const sectionFocused = activeView === "section" && sectionFocus
      && sectionFocus.center.every((v,i) => v === point[i]);
    const lot = sectionFeature();
    get("refuge-cut").hidden = !sectionFocused && !lot;
    get("refuge-cut").textContent = sectionFocused ? "Revoir toute la coupe" :
      lot?.kind === "refuge" ? "Cadrer l’abri en coupe" :
      lot?.route ? "Cadrer la chaussée en coupe" : "Cadrer la parcelle en coupe";
    if (activeView === "section" && index >= 0) {
      displayedSectionRange=section(get("cut"), survey, index, sectionFocused ? sectionFocus.span : 0, {
        seaFillsCaves:false, showSurfaceWater:true, z:point[1], elevationRange:sectionRange, settlementVertices:sectionVertices(),
      });
    }
    if (activeView === "map") {
      const draft = { x: eventFields.x.valueAsNumber, z: eventFields.z.valueAsNumber,
        bearing: eventFields.bearing.valueAsNumber, radius: eventFields.radius.valueAsNumber, kind: "sculpt", brushKind: eventFields.kind.value, ...art.values() };
      const entry = findSelected();
      const location = entry?.path?.[0] ?? [entry?.x, entry?.z];
      const mark = activeTab === "events" && entry?.radius && !placing && location.every(Number.isFinite)
        ? { ...entry, brushKind: entry.kind, x: location[0], z: location[1], bearing: entry.bearing || 0, kind: "sculpt" } : null;
      const marker = brushArmed && hover ? { ...draft, x: hover[0], z: hover[1], bearing: draft.bearing || 0 } : draft;
      const preview = activeTab === "events" && (placing || brushArmed && hover) && marker.radius > 0
        && [marker.x, marker.z, marker.bearing].every(Number.isFinite) ? marker : null;
      const motif = {
        x: motifFields.x.valueAsNumber, z: motifFields.z.valueAsNumber, radius: motifFields.radius.valueAsNumber,
        bearing: motifFields.bearing.valueAsNumber, kind: "sculpt"
      };
      const motifPreview = activeTab === "events" && get("motif-panel").open && motifFields.motif.value
        && [motif.x, motif.z, motif.radius, motif.bearing].every(Number.isFinite) ? motif : null;
      draw(map, survey, raster, -1, point, mark ? [mark] : [], preview || motifPreview, mapNav.view);
      if (activeTab === "events" && eventFields.kind.value === "excavate") {
        const path = excavationPath(entry);
        if (path.every(position => position.every(Number.isFinite))) drawPath(path);
      }
      if (activeTab === "masks") {
        overlayMask();
        if (hover && get("mask-tool").value !== "features") {
          const position = mapNav.transform();
          const context = map.getContext("2d");
          const center = position.point(...hover), radius = Number(get("mask-radius").value) * position.ppm;
          context.save();
          context.beginPath();
          context.arc(...center, radius, 0, 2 * Math.PI);
          context.strokeStyle = "#fff3c7";
          context.stroke();
          const hardness = 1 - get("mask-softness").valueAsNumber / 100;
          if (get("mask-kind").value === "influence" && hardness > 0 && hardness < 1) {
            context.setLineDash([3,3]);
            context.beginPath();
            context.arc(...center, radius * hardness, 0, 2 * Math.PI);
            context.stroke();
          }
          context.restore();
        }
      }
    }
    if (index >= 0) {
      const { elevation, water } = survey;
      const layer = get("layer").value;
      const plant = survey.plants?.find(p => p.cell === index);
      get("probe").textContent = "X " + whole.format(point[0]) + " m · Z " + whole.format(point[1]) + " m · Altitude "
        + precision.format(elevation[index]) + " m"
        + (activeTab === "masks" ? " · Pente " + precision.format(slopeAtCell(survey, index)) + "°" : "")
        + " · Eau " + precision.format(water?.[index] ?? 0) + " m"
        + berthReading(survey.settlements, point)
        + (survey.cave_water_m3 > 0 ? " · Eau souterraine du projet " + precision.format(survey.cave_water_m3) + " m³" : "")
        + settlementReading(survey,point,precision)
        + (plant ? " · " + (plant.species === "tree" ? "Arbre" : "Champignon") + " "
          + ["jeune", "en croissance", "mature"][plant.stage] + " · Hauteur " + precision.format(plant.height)
          + " m · Diamètre " + precision.format(plant.radius * 2) + " m" + (plant.joints ? " · "+plant.descending_axes+" axes plongeants · profondeur "+precision.format(plant.root_depth)+" m" : "") : "")
        + (growthLayers[layer] ? " · " + growthLayers[layer].name + " "
          + layerReading(layer, survey[layer]?.[index]) : "");
    }
  }

  function drawPath(path) {
    const transform = mapNav.transform();
    const context = map.getContext("2d");
    context.save();
    context.beginPath();
    context.rect(transform.left, transform.top, raster.width * transform.scale, raster.height * transform.scale);
    context.clip();
    context.beginPath();
    path.forEach((position, index) => {
      const pixels = transform.point(...position);
      if (index === 0) context.moveTo(...pixels);
      else context.lineTo(...pixels);
    });
    context.strokeStyle = "#fff3c7";
    context.setLineDash([6, 4]);
    context.lineWidth = 2;
    context.stroke();
    context.restore();
  }

  function paintLayer() {
    if (!survey) return;
    const delta = comparison?.delta;
    const displaysComparison = delta && comparison.width === survey.width && comparison.height === survey.height;
    const source = displaysComparison ? { ...survey, sculpt: new Float32Array(bytes(delta).buffer) } : survey;
    const layerName = displaysComparison ? "sculpt" : get("layer").value;
    let overlay = null;
    if (layerName === "field_mask" && influenceForm) {
      const f = influenceForm.elements;
      if (f.field_name?.value) {
        overlay = {
          field: f.field_name.value,
          min: f.field_min.value !== "" ? f.field_min.valueAsNumber : undefined,
          max: f.field_max.value !== "" ? f.field_max.valueAsNumber : undefined,
          feather: f.field_feather.value !== "" ? f.field_feather.valueAsNumber : 0,
          invert: Boolean(f.field_invert.checked),
        };
      }
    }
    raster = paint(source, layerName, 315, [], overlay);
    updateViewportHud();
    paintSoon();
  }

  function replace(next, reset = false, scene, confirmedSurvey) {
    if (reset) {
      stopPlayback();
      sectionFocus = sectionGeometry = undefined;
      get("refuge-cut").hidden = true;
    }
    stroke = undefined;
    activeMaskImage = null;
    clearSection();
    voxelRequest++;
    if (reset) {
      voxelFrame=voxelDisplay=pendingCamera=undefined;
      setSectionRange(); mapNav.restore(); mapNav.setPan(false); review.reset();
    }
    project = next;
    validity++;
    validProject = false;
    if (reset) {
      selected = null;
      selectedInfluence = null;
      rawSurvey = undefined;
      survey = undefined;
      raster = undefined;
      currentCycle = -1;
      historyState = createHistory({ project: next, audition: false });
      const shape = grid(project);
      point = scene?.probe ?? shape.origin.map((value, i) => value + shape.pitch * (i === 0 ? shape.width : shape.height) / 2);
      compareForm.elements.start.value = scene?.compare?.start ?? 0;
      setPlacing(false);
      setBrush(false);
      map.getContext("2d").clearRect(0, 0, map.width, map.height);
      get("cut").getContext("2d").clearRect(0, 0, get("cut").width, get("cut").height);
      get("probe").textContent = "—";
      setView(scene?.opening_view === "section" ? "section" : "map");
      viewport?.reset();
      orbitSurvey = undefined;
      orbitMesh = undefined;
    }
    syncAll();
    syncBranches();
    autosave();
    if (confirmedSurvey) {
      comparison = undefined;
      showSurvey(confirmedSurvey, confirmedSurvey.cycle);
      needsSample = false;
      validProject = true;
      showBudget();
      refreshActions();
    } else if (mode === "pipeline") {
      invalidateSurvey();
      if (project.recipe.passes == null) queueSample(0, { initial: true });
      else message("Recette prête. Exécutez-la pour actualiser le terrain.");
    } else {
      queueSample();
    }
  }

  function commit(next, confirmedSurvey, audition = false) {
    if (!audition && !confirmedSurvey && next.strokes?.length) retimeStrokes(project, next);
    historyState = commitState(historyState, { project: next, audition }, audition ? "audition" : "");
    replace(next, false, undefined, confirmedSurvey);
    if (audition && mode === "pipeline") queueSample();
  }

  function syncBranches() {
    const select = get("branch-select");
    if (!select || !historyState) return;
    const names = listBranches(historyState);
    select.replaceChildren(...names.map(n => new Option(n, n)));
    select.value = historyState.activeBranch;
  }

  function syncOrbitGizmo() {
    if (!viewport || !["3d", "caves"].includes(activeView)) return;
    const inf = selectedInfluence && (project?.influences || []).find(i => i.id === selectedInfluence);
    const ev = inf || findSelected();
    if (ev && Number.isFinite(ev.x) && Number.isFinite(ev.z) && (ev.radius ?? 0) > 0) {
      viewport.setGizmo(ev.x, ev.z, ev.radius, true, Number.isFinite(ev.bearing) ? ev.bearing : null);
    } else {
      viewport.setGizmo(0, 0, 0, false);
    }
  }

  function syncInfluences() {
    const list = get("influence-list");
    const diag = get("influence-diagnostics");
    if (!list || !project) return;
    const reports = rawSurvey?.influence_reports || [];
    renderInfluenceLanes(list, project.influences || [], reports, {
      selectedId: selectedInfluence,
      totalCycles: Math.max(1, totalCycles(project)),
      onSelect(id) {
        selectedInfluence = id;
        const found = (project.influences || []).find(i => i.id === id);
        if (found) populateInfluenceForm(influenceForm, found, selectedCycle());
        syncInfluences();
        syncOrbitGizmo();
        paintLayer();
      },
      onToggleMute(id) {
        commit(toggleInfluenceMute(project, id), undefined, true);
      },
      onAdjustRange(id, delta) {
        const current = (project.influences || []).find(i => i.id === id);
        if (!current) return;
        const end = Math.max(current.start_tick, Math.min(512, (current.end_tick ?? current.start_tick + 1) + delta));
        commit(upsertInfluence({ ...project, revision: 2 }, { ...current, end_tick: end }));
      },
      onDelete(id) {
        if (selectedInfluence === id) selectedInfluence = null;
        commit(removeInfluence(project, id));
      },
    });
    if (diag) renderDiagnostics(diag, reports);
    syncSequencer();
  }

  function syncSequencer() {
    const seqEl = get("sequencer");
    if (!seqEl || !project) return;
    renderSequencer(seqEl, {
      sequence: latestSequence,
      influences: project.influences || [],
      reports: rawSurvey?.influence_reports || [],
      totalCycles: Math.max(1, totalCycles(project)),
      currentCycle: Math.max(0, selectedCycle()),
      selectedEventId: selected,
      selectedInfluenceId: selectedInfluence,
      onSelectEvent(id) {
        const match = latestSequence.find(item => item.entry.id === id);
        if (!match) return;
        selected = id;
        setPlacing(false);
        eventForm(match.entry);
        listEvents();
        showBudget();
        selectTab("events");
      },
      onSelectInfluence(id) {
        selectedInfluence = id;
        const found = (project.influences || []).find(i => i.id === id);
        if (found) populateInfluenceForm(influenceForm, found, selectedCycle());
        syncInfluences();
        syncOrbitGizmo();
        selectTab("influences");
      },
      onScrub(cycle) {
        stopPlayback();
        updateView({ cycles: cycle });
        labelCycle();
        queueSample(80);
      },
    });
  }

  function syncSceneSummary() {
    const el = get("scene-summary");
    if (!el || !project) return;
    const shape = grid(project);
    const passes = (project.recipe.passes || []).length;
    const strokes = (project.strokes || []).length;
    const influences = (project.influences || []).length;
    el.innerHTML =
      `<div>Grille : <strong>${shape.width} × ${shape.height}</strong> (${precision.format(shape.pitch)} m)</div>` +
      `<div>Horizon : <strong>${totalCycles(project)}</strong> cycles</div>` +
      `<div>Opérations : <strong>${passes}</strong> · Gestes : <strong>${strokes}</strong> · Influences : <strong>${influences}</strong></div>`;
  }

  function syncTerrain() {
    const shape = grid(project);
    terrainFields.width.value = shape.width;
    terrainFields.height.value = shape.height;
    terrainFields.pitch.value = shape.pitch;
    terrainFields.seed.value = project.recipe.variation;
    terrainFields.substrate.value = project.recipe.substrate ?? 0;
    if (terrainFields.sea_level) {
      const sl = project.recipe.sea_level;
      terrainFields.sea_level.value = sl === undefined ? "0" : (sl ?? "");
    }
    if (terrainFields.floor) {
      terrainFields.floor.value = project.floor ?? "";
    }
    if (terrainFields.total_cycles) {
      terrainFields.total_cycles.value = project.total_cycles ?? "";
    }
    for (const name of ["width", "height", "pitch", "substrate"]) terrainFields[name].disabled = Boolean(project.substrate);
    get("remove-height").hidden = !project.substrate;
    heightFields.pitch.value = shape.pitch;
    get("size").textContent = whole.format(shape.width * shape.pitch) + " × " + whole.format(shape.height * shape.pitch)
      + " m · " + shape.width + " × " + shape.height + " échantillons · pas " + precision.format(shape.pitch) + " m";
  }

  function syncMaterials() {
    const name = materialFields.material.value;
    const material = project.recipe.materials?.[name];
    materialFields.cohesion.value = material?.cohesion ?? materials[name][1];
    materialFields.weathering.value = material?.weathering ?? 1;
    get("material-default").disabled = !material;
  }

  function syncAll() {
    if (!project) return;
    syncTerrain();
    syncMaterials();
    get("name").value = project.recipe.title || "Projet sans titre";
    get("layer").value = project.view.layer || "relief";
    if (!get("layer").value) get("layer").value = "relief";
    labelCycle();
    listEvents();
    eventForm(findSelected());
    syncInfluences();
    if (selectedInfluence) {
      const inf = (project.influences || []).find(i => i.id === selectedInfluence);
      populateInfluenceForm(influenceForm, inf || null, selectedCycle());
    }
    syncSceneSummary();
    activeMaskImage = null;
    refreshActions();
  }

  function entries() {
    return [...(project.recipe.events || []), ...(project.recipe.passes || []), ...project.events,
      ...project.strokes.map(stamp => ({ ...stamp.process, id: stamp.id }))];
  }

  function findSelected() {
    return entries().find(entry => entry.id === selected);
  }

  function listEvents() {
    const list = get("steps");
    list.replaceChildren();
    let tick = 0;
    const initial = project.recipe.events || [];
    const passes = project.recipe.passes || [];
    const sequence = [
      ...initial.map((entry, index) => ({ entry, at: 0, index, source: "initial" })),
      ...passes.map((pass, index) => {
        const at = tick;
        tick += pass.cycles;
        return { entry: pass, at, index, source: "passes" };
      }),
      ...project.events.map((entry, index) => ({ entry, at: entry.cycle, index, source: "events" }))
    ];
    for (const row of sequence) row.end = row.at + (row.entry.cycles || row.entry.duration || 0);
    for (const [index, stamp] of project.strokes.entries()) {
      const length = duration(stamp.process);
      for (const row of sequence) {
        if (row.at > stamp.at || row.at === stamp.at && row.end > row.at) {
          row.at += length;
          row.end += length;
        } else if (row.end > stamp.at) row.end += length;
      }
      sequence.push({ entry: { ...stamp.process, id: stamp.id }, at: stamp.at, end: stamp.at + length, index, source: "strokes" });
    }
    sequence.sort((a, b) => a.at - b.at || Number(a.source === "passes") - Number(b.source === "passes"));
    latestSequence = sequence;
    for (const { entry, at, end, index, source } of sequence) {
      const label = entry.caption || palette[entry.kind]?.[0] || entry.kind;
      const row = document.createElement("li");
      const info = button(label, () => {
        selected = entry.id;
        setPlacing(false);
        eventForm(entry);
        listEvents();
        showBudget();
        paintSoon();
      });
      info.setAttribute("aria-pressed", String(entry.id === selected));
      const detail = document.createElement("small");
      const timing = source === "initial" ? "Climat initial" : end > at ? at + " → " + end : "Cycle " + at;
      detail.textContent = [source === "strokes" ? "Geste" : "", entry.chapter, timing].filter(Boolean).join(" · ");
      if (entry.muted) {
        row.classList.add("muted-operation");
        detail.textContent += " · Désactivé";
      }
      info.append(" ", detail);
      const include = document.createElement("input");
      include.type = "checkbox";
      include.dataset.muteId = entry.id;
      include.checked = !entry.muted;
      include.setAttribute("aria-label", "Inclure " + label + " dans la simulation");
      include.title = (entry.muted ? "Réactiver " : "Désactiver ") + label + " et recalculer au cycle affiché";
      include.addEventListener("change", () => {
        audition(source, index, include.checked);
        focusMute(entry.id);
      });
      row.append(info, include);
      list.append(row);
      if (mode === "step") continue;
      const remove = button("×", () => {
        const next = structuredClone(project);
        group(next, source).splice(index, 1);
        selected = null;
        commit(next);
      }, "Supprimer " + label);
      if (source === "strokes") {
        row.append(remove);
        continue;
      }
      const before = button("↑", () => move(source, index, -1), "Monter " + label);
      const after = button("↓", () => move(source, index, 1), "Descendre " + label);
      const neighbors = group(project, source);
      before.disabled = index === 0 || source === "events" && neighbors[index - 1]?.cycle !== entry.cycle;
      after.disabled = index === neighbors.length - 1 || source === "events" && neighbors[index + 1]?.cycle !== entry.cycle;
      row.append(before, after, remove);
    }
    syncSequencer();
  }

  function focusMute(id) {
    get("steps").querySelector('[data-mute-id="' + CSS.escape(id) + '"]')?.focus({preventScroll:true});
  }

  function audition(source, index, included) {
    const inRecipe = source === "initial" || source === "passes";
    const timeline = inRecipe ? project.recipe : project;
    const key = source === "initial" ? "events" : source;
    const items = [...timeline[key]];
    const item = items[index];
    const process = {...(source === "strokes" ? item.process : item)};
    if (included) delete process.muted;
    else process.muted = true;
    items[index] = source === "strokes" ? {...item, process} : process;
    const updated = {...timeline, [key]:items};
    selected = item.id;
    commit(inRecipe ? {...project, recipe:updated} : updated, undefined, true);
  }

  function showBudget() {
    const output = get("event-budget");
    const selectedPass = (project.recipe.passes || []).findIndex(entry => entry.id === selected);
    const budget = selectedPass >= 0 ? survey?.budgets?.[selectedPass] :
      survey?.events_applied?.find(entry => entry.id === selected) ?? survey?.strokes_applied?.find(entry => entry.id === selected);
    output.hidden = needsSample || !budget;
    if (output.hidden) return;
    const labels = {
      added_m3: "Apport solide", moved_m3: "Transport", water_added_m3: "Eau apportée", dissolved_m3: "Roche dissoute",
      removed_m3: "Déblais", uplift_m3: "Soulèvement", subsidence_m3: "Affaissement", growth_m3: "Croissance souterraine",
      retained_m3: "Cendres retenues", exported_m3: "Sortie"
    };
    const values = Object.entries(labels).filter(([key]) => budget[key] > 0 &&
      (key !== "moved_m3" || budget.structures_started == null))
      .map(([key, label]) => label + " " + precision.format(budget[key]) + " m³");
    values.push(...processFigures(budget));
    if (budget.local_pitch_m > 0) values.push("Maille locale " + budget.local_pitch_m.toLocaleString("fr", {maximumSignificantDigits: 4}) + " m");
    if (budget.muted) values.push(budget.cycles ? "Désactivé · " + budget.cycles + (budget.cycles === 1 ? " cycle conservé" : " cycles conservés") : "Désactivé");
    if (budget.plants_established != null) values.push(whole.format(budget.plants_established) + " nouveaux plants");
    if (budget.stem_height_gain_m != null) values.push(precision.format(budget.stem_height_gain_m) + " m de pousse cumulée");
    if (budget.cover_gain_m2 != null) values.push(precision.format(budget.cover_gain_m2) + " m² de couverture gagnés");
    if (!budget.muted && budget.kind === "beach" && !budget.added_m3) values.push("Aucun dépôt sur ce rivage");
    if (budget.shifted_column_steps != null) values.push(whole.format(budget.shifted_column_steps) + " déplacements d’une colonne d’une maille");
    output.textContent = values.join(" · ");
    output.hidden = !values.length;
  }

  function group(document, source) {
    if (source === "strokes") return document.strokes;
    if (source === "initial") return document.recipe.events;
    if (source === "passes") return document.recipe.passes;
    return document.events;
  }

  function move(source, index, step) {
    const next = structuredClone(project);
    const entries = group(next, source);
    const other = index + step;
    [entries[index], entries[other]] = [entries[other], entries[index]];
    commit(next);
  }

  function eventFieldsForKind() {
    const kind = eventFields.kind.value;
    const isWeather = weatherKinds.has(kind);
    const excavation = kind === "excavate";
    const timed = isWeather || excavation;
    const initialWeather = mode === "pipeline" && isWeather && project.recipe.events?.some(entry => entry.id === selected);
    const dated = timed && mode === "pipeline" && !initialWeather && !project.strokes.some(stamp => stamp.id === selected);
    get("weather-fields").hidden = !dated;
    get("excavation-fields").hidden = !excavation;
    get("passage-fields").hidden = isWeather;
    eventFields.cycle.disabled = !dated;
    eventFields.cycle.required = !eventFields.cycle.disabled;
    eventFields.cycle.max = excavation ? 127 : 128;
    eventFields.cycles.disabled = isWeather;
    eventFields.cycles.required = !isWeather;
    for (const name of ["end_x", "end_z", "depth"]) {
      eventFields[name].disabled = !excavation;
      eventFields[name].required = excavation;
    }
    eventFields.resolution_m.min = excavation ? "0.001" : "1e-45";
    if (excavation) eventFields.resolution_m.max = "64";
    else eventFields.resolution_m.removeAttribute("max");
    eventFields.resolution_m.disabled = isWeather;
    eventFields.resolution_m.parentElement.hidden = isWeather;
    eventFields.strength.disabled = excavation;
    eventFields.strength.required = !excavation;
    eventFields.strength.max = isWeather ? 5 : 8;
    eventFields.strength.min = isWeather ? 1 : 0.1;
    eventFields.strength.step = isWeather ? 1 : "any";
    eventFields.radius.min = isWeather ? 80 : excavation ? 0.5 : globalKinds.has(kind) ? 0 : 40;
    eventFields.radius.max = isWeather ? 640 : 1600;
    eventFields.radius.step = excavation ? "any" : 1;
    eventFields.bearing.disabled = excavation || !directed(kind);
    eventFields.bearing.required = !eventFields.bearing.disabled;
    eventFields.bearing.parentElement.hidden = eventFields.bearing.disabled;
    for (const name of ["x", "z", "radius"]) eventFields[name].required = true;
    get("event-help").textContent = palette[kind][1] + (globalKinds.has(kind) ? " Un rayon de 0 agit sur tout le domaine." : "")
      + (initialWeather ? " Le climat initial s’applique à la formation du substrat." : "");
  }

  function eventForm(entry) {
    const [x, z] = point.map(Math.round);
    const defaults = { kind: "vent", caption: "", chapter: "", cycles: 12, strength: 3, x, z, radius: 240, bearing: 0,
      cycle: Math.min(totalCycles(project), Math.max(0, Number(get("playhead").value))), depth: 12, resolution_m: "", end_x: x + 120, end_z: z };
    const merged = { ...defaults, ...entry };
    if (entry?.kind === "excavate") {
      const start = entry.path?.[0] ?? [entry.x ?? x, entry.z ?? z];
      const length = entry.length ?? 120;
      const bearing = (entry.bearing ?? 0) * Math.PI / 180;
      const end = entry.path?.at(-1) ?? [start[0] + Math.sin(bearing) * length, start[1] - Math.cos(bearing) * length];
      Object.assign(merged, { x: Math.round(start[0]), z: Math.round(start[1]), end_x: Math.round(end[0]), end_z: Math.round(end[1]), cycles: entry.duration || 1 });
    }
    for (const key of Object.keys(defaults)) eventFields[key].value = merged[key];
    art.set(merged.kind, merged);
    get("event-submit").textContent = mode === "step" ? "Appliquer au terrain affiché"
      : entry ? "Appliquer les réglages" : "Ajouter à la chronologie";
    eventFieldsForKind();
  }

  function setPlacing(target) {
    placing = target || null;
    if (placing && brushArmed) setBrush(false);
    get("place").setAttribute("aria-pressed", String(placing === "start"));
    get("place").textContent = placing === "start" ? "Choisir le départ sur la carte" : "Placer sur la carte";
    get("place-end").setAttribute("aria-pressed", String(placing === "end"));
    get("place-end").textContent = placing === "end" ? "Choisir l’arrivée sur la carte" : "Placer l’arrivée sur la carte";
    if (placing) {mapNav.setPan(false); setView("map");}
    paintSoon();
  }

  function excavationPath(previous) {
    const start = [eventFields.x.valueAsNumber, eventFields.z.valueAsNumber];
    const end = [eventFields.end_x.valueAsNumber, eventFields.end_z.valueAsNumber];
    const points = previous?.path;
    if (!points || points.length < 2) return [start, end];
    const beginning = points[0].map(Math.round);
    const ending = points.at(-1).map(Math.round);
    const translation = start.map((value, axis) => value - beginning[axis]);
    if (ending.every((value, axis) => value + translation[axis] === end[axis])) {
      return points.map(position => position.map((value, axis) => value + translation[axis]));
    }
    return [start, ...points.slice(1, -1), end];
  }

  function setPoint(coordinates) {
    if (cell(grid(project), coordinates) < 0) return;
    point = coordinates;
    if (placing && activeTab === "events") {
      const x = Math.round(point[0]), z = Math.round(point[1]);
      if (placing === "end") {
        eventFields.end_x.value = x;
        eventFields.end_z.value = z;
      } else {
        const dx = x - eventFields.x.valueAsNumber;
        const dz = z - eventFields.z.valueAsNumber;
        eventFields.x.value = x;
        eventFields.z.value = z;
        if (eventFields.kind.value === "excavate") {
          eventFields.end_x.value = eventFields.end_x.valueAsNumber + dx;
          eventFields.end_z.value = eventFields.end_z.valueAsNumber + dz;
        }
      }
      setPlacing(false);
    }
    paintSoon();
  }

  function brushAt(location) {
    const { shape, values, radius, value } = stroke;
    const x0 = Math.max(0, Math.floor((location[0] - radius - shape.origin[0]) / shape.pitch));
    const x1 = Math.min(shape.width - 1, Math.floor((location[0] + radius - shape.origin[0]) / shape.pitch));
    const z0 = Math.max(0, Math.floor((location[1] - radius - shape.origin[1]) / shape.pitch));
    const z1 = Math.min(shape.height - 1, Math.floor((location[1] + radius - shape.origin[1]) / shape.pitch));
    for (let row = z0; row <= z1; row++) for (let column = x0; column <= x1; column++) {
      const x = shape.origin[0] + (column + 0.5) * shape.pitch;
      const z = shape.origin[1] + (row + 0.5) * shape.pitch;
      const distance = Math.hypot(x - location[0], z - location[1]);
      if (distance > radius) continue;
      const index = row * shape.width + column;
      let next = value;
      if (stroke.kind === "influence") {
        const falloff = stroke.softness ? Math.min(1, (radius - distance) / (radius * stroke.softness)) : 1;
        const initial = stroke.original[index];
        const target = Math.round(initial + (value - initial) * stroke.strength * falloff);
        next = value === 0 ? Math.min(values[index], target) : Math.max(values[index], target);
      }
      if (values[index] === next) continue;
      values[index] = next;
      stroke.changed = true;
    }
  }

  function startStroke(location, pointer) {
    const shape = grid(project);
    const kind = get("mask-kind").value;
    if (kind === "influence" && (!get("mask-strength").reportValidity() || !get("mask-softness").reportValidity())) return;
    const erase = get("mask-tool").value === "erase";
    const existing = project.masks[kind];
    const values = existing ? bytes(existing) : new Uint8Array(shape.width * shape.height).fill(kind === "influence" ? 255 : 0);
    const value = kind === "protection" ? (erase ? 0 : 255) : (erase ? 255 : 0);
    stroke = { shape, kind, value, values, original: kind === "influence" ? values.slice() : null,
      strength: get("mask-strength").valueAsNumber / 100, softness: get("mask-softness").valueAsNumber / 100,
      previous: location, radius: Number(get("mask-radius").value), pointer, changed: false };
    brushAt(location);
  }

  function continueStroke(location) {
    const [x, z] = stroke.previous;
    const steps = Math.max(1, Math.ceil(Math.hypot(location[0] - x, location[1] - z) / Math.max(stroke.shape.pitch, stroke.radius * 0.25)));
    for (let i = 1; i <= steps; i++) brushAt([x + (location[0] - x) * i / steps, z + (location[1] - z) * i / steps]);
    stroke.previous = location;
  }

  function endStroke(apply) {
    const finished = stroke;
    stroke = undefined;
    activeMaskImage = null;
    if (finished && apply && finished.changed) {
      commit({ ...project, masks: { ...project.masks, [finished.kind]: encoded(finished.values) } });
    }
    paintSoon();
  }

  function setScene(id) {
    currentScene = id;
    get("reset-scene").disabled = !id;
    const url = new URL(location.href);
    url.searchParams.set("project", id || "");
    history.replaceState(null, "", url);
  }

  async function loadScene(id, draft) {
    const token = ++operationToken;
    const list = loadScenes();
    let document = draft;
    if (document === undefined) document = await recover(id).catch(() => undefined);
    if (!document) {
      const response = await fetch("/api/v2/scenes/" + encodeURIComponent(id)).then(successful);
      document = (await response.json()).project;
    }
    await list;
    if (token !== operationToken) return;
    const next = normalize(document);
    setScene(id);
    replace(next, true, scenes.get(id));
    for (const control of get("scene-list").querySelectorAll("[data-scene]")) {
      control.setAttribute("aria-pressed", String(control.dataset.scene === id));
    }
    selectTab("events");
  }

  function chooseMotif() {
    const motif = motifs.get(motifFields.motif.value);
    get("motif-append").disabled = !motif;
    get("motif-trace").textContent = motif?.trace || "";
    if (motif) {
      motifFields.radius.value = motif.frame?.radius ?? 550;
      motifFields.bearing.value = motif.frame?.bearing ?? 0;
      positionMotif();
    }
  }

  function positionMotif() {
    [motifFields.x.value, motifFields.z.value] = point.map(Math.round);
    paintSoon();
  }

  function registerMotif(key, motif) {
    motifs.set(key, motif);
    motifFields.motif.add(new Option(motif.title, key));
  }

  async function loadMotifs() {
    const response = await fetch("/api/v1/catalog").then(successful);
    const data = await response.json();
    for (const motif of data.motifs) registerMotif(motif.id, motif);
    chooseMotif();
  }

  async function loadRigs() {
    if (rigCatalog) return rigCatalog;
    rigCatalog = (async () => {
      const response = await fetch("/api/v1/catalog").then(successful);
      const data = await response.json();
      const select = get("rig-select");
      if (select && Array.isArray(data.rigs)) {
        for (const rig of data.rigs) {
          if (!rigs.has(rig.id)) {
            rigs.set(rig.id, rig);
            select.add(new Option(rig.title, rig.id));
          }
        }
      }
      return data.rigs || [];
    })().catch(error => {
      rigCatalog = undefined;
      message(error.message);
    });
    return rigCatalog;
  }

  async function loadScenes() {
    sceneCatalog ??= renderScenes();
    try {
      await sceneCatalog;
    } catch (error) {
      sceneCatalog = undefined;
      message(error.message);
    }
  }

  async function renderScenes() {
    const list = get("scene-list");
    const response = await fetch("/api/v2/scenes").then(successful);
    const data = await response.json();
    for (const scene of data.scenes) {
      scenes.set(scene.id, scene);
      const card = button(scene.title, () => loadScene(scene.id).catch(error => message(error.message)));
      card.dataset.scene = scene.id;
      card.setAttribute("aria-pressed", String(scene.id === currentScene));
      card.replaceChildren();
      if (scene.thumbnail?.startsWith("/gallery/")) {
        const image = document.createElement("img");
        image.src = scene.thumbnail;
        image.alt = "";
        image.loading = "lazy";
        card.append(image);
      }
      const title = document.createElement("strong");
      title.textContent = scene.title;
      card.append(title);
      const description = document.createElement("small");
      description.textContent = scene.description ?? "";
      card.append(description);
      if (scene.study) {
        const {concept, panel, gestures, question} = scene.study;
        const painting = document.createElement("span");
        painting.className = "region-painting";
        painting.style.backgroundImage = `url("${concept}")`;
        if (panel !== null) {
          painting.style.backgroundSize = "200% 200%";
          painting.style.backgroundPosition = `${panel % 2 * 100}% ${Math.floor(panel / 2) * 100}%`;
        }
        card.prepend(painting);
        const scope = document.createElement("small");
        scope.textContent = `Concept cible · ${gestures} gestes. ${question}`;
        card.append(scope);
      }
      list.append(card);
      if (scene.study?.pending.length) {
        const details = document.createElement("details");
        const summary = document.createElement("summary");
        summary.textContent = "Objectifs à réaliser · " + scene.title;
        const outcomes = document.createElement("ul");
        for (const [, criterion] of scene.study.pending) {
          const item = document.createElement("li");
          item.textContent = criterion;
          outcomes.append(item);
        }
        details.append(summary, outcomes);
        list.append(details);
      }
    }
  }

  async function fileAction(action) {
    busyWithFile = true;
    refreshActions();
    try {
      await action();
    } catch (error) {
      message(error.message);
    } finally {
      busyWithFile = false;
      refreshActions();
    }
  }

  async function openFile(file) {
    const token = ++operationToken;
    const version = validity, startCycle = currentCycle, originalMode = mode;
    let document;
    if (file.name.toLowerCase().endsWith(".json")) {
      if (file.size > 8 * 1024 * 1024) throw Error("Fichier JSON trop volumineux.");
      const input = JSON.parse(await file.text());
      if (input?.format === "terrain-passes" && Array.isArray(input.passes)) {
        if (token !== operationToken) return;
        if (version !== validity || mode !== originalMode || currentCycle !== startCycle) {
          throw Error("Le terrain a changé pendant l’importation. Réessayez.");
        }
        if (input.revision !== 1 || input.passes.some(pass => !Object.hasOwn(operations, pass?.kind) ||
          !Number.isInteger(pass.cycles) || pass.cycles < 1 || pass.cycles > 48)) {
          throw Error("Les opérations du fichier de passes sont invalides.");
        }
        if (mode === "step") {
          if (!canStamp(true)) throw Error("Affichez le terrain à pleine résolution avant d’importer des passes.");
          await applyProcesses(input.passes);
        } else {
          appendPasses(input.passes);
        }
        return;
      }
    }
    const response = await fetch("/api/v2/project/open", { method: "POST", body: file }).then(successful);
    document = (await response.json()).project;
    if (token !== operationToken) return;
    const next = normalize(document);
    setScene();
    replace(next, true);
  }

  function appendPasses(additions) {
    if (!additions.length) return;
    if (project.recipe.passes == null) throw Error("Attendez le chargement des passes initiales.");
    const added = additions.map(pass => ({ ...pass, id: identifier() }));
    const passes = [...project.recipe.passes, ...added];
    const next = { ...project, recipe: { ...project.recipe, passes } };
    if (passes.length > 64 || totalCycles(next) > 512) {
      throw Error("Le projet accepte jusqu’à 64 passes et 512 cycles.");
    }
    selected = added[0].id;
    commit(next);
  }

  async function toggle(show = true) {
    active = Boolean(show);
    workspace.hidden = !active;
    get("files").hidden = !active;
    if (!active) return;
    if (project) {
      setScene(currentScene);
      if (needsSample && mode === "step") queueSample();
      paintSoon();
      refreshActions();
      return;
    }
    const route = new URLSearchParams(location.search);
    const requestedScene = route.get("project");
    if (requestedScene) {
      await loadScene(requestedScene);
      return;
    }
    let recovered;
    try {
      recovered = await recover();
    } catch {
      // The workbench still supports manual project files in private browsing.
    }
    if (!active || project) return;
    setScene();
    replace(normalize(recovered ?? fromRecipe(route.has("project") ? undefined : legacyRecipe())), true);
  }

  get("reset-scene").onclick = () => {
    if (currentScene && confirm("Remplacer les modifications de cette scène par sa version d’origine ?")) {
      loadScene(currentScene, null).catch(error => message(error.message));
    }
  };
  get("mode-step").onclick = () => project && switchMode("step");
  get("mode-pipeline").onclick = () => project && switchMode("pipeline");
  get("run-pipeline").onclick = () => {
    get("preview").checked = false;
    queueSample(0, { fullPipeline: true });
  };
  get("download-recipe").onclick = () => {
    download(new Blob([JSON.stringify(project, null, 2) + "\n"], { type: "application/json" }),
      slug(project.recipe.title) + "-recette.json");
  };
  get("brush").onclick = () => setBrush(!brushArmed);
  get("blank").onclick = () => {
    operationToken++;
    setScene();
    replace(normalize(fromRecipe()), true);
    selectTab("events");
  };
  get("open").onclick = () => get("file").click();
  get("file").onchange = e => {
    const file = e.target.files[0];
    e.target.value = "";
    if (file) fileAction(() => openFile(file));
  };
  get("save").onclick = () => fileAction(async () => {
    const snapshot = project;
    const response = await jsonPost("/api/v2/project/save", { project: snapshot });
    download(await response.blob(), slug(snapshot.recipe.title) + ".iwg");
    if (snapshot === project) {
      message("Projet enregistré.");
    }
  });
  get("export").onclick = async () => {
    const job = {};
    exportJob = job;
    refreshActions();
    const geometry = get("export-geometry").value;
    const payload = renderBody("export", { start: compareForm.elements.start.valueAsNumber || 0, geometry });
    const frameName = payload.cycles < 0 ? "final" : "cycle-" + selectedCycle();
    const name = slug(payload.project.recipe.title) + "-" + frameName + "-dcc.zip";
    message("Fabrication du paquet DCC…");
    try {
      const response = await runJob(job, payload, value => {
        if (job === exportJob && Number.isFinite(value)) message("Fabrication du paquet DCC · " + whole.format(value) + " %");
      });
      if (!response || job.canceled) return;
      const file = await response.blob();
      if (job.canceled) return;
      download(file, name);
      if (payload.project === project) {
        validProject = true;
      }
      message("Paquet DCC exporté.");
    } catch (error) {
      if (!job.canceled) message(error.message);
    } finally {
      if (job === exportJob) exportJob = undefined;
      refreshActions();
    }
  };
  get("cancel").onclick = () => {
    cancel(exportJob || renderJob);
    if (exportJob) exportJob = undefined;
    else renderJob = undefined;
    message("Calcul annulé. Le dernier aperçu reste affiché.");
    refreshActions();
  };
  function applyRestored(restored, auditionFlag) {
    if (!restored) return;
    const focusedMute = document.activeElement?.dataset.muteId;
    const view = { ...(auditionFlag ? project.view : restored.project.view) };
    if (project.view.bookmarks) view.bookmarks = project.view.bookmarks;
    else delete view.bookmarks;
    replace({ ...restored.project, view });
    if (focusedMute) focusMute(focusedMute);
    if (auditionFlag && mode === "pipeline") queueSample();
  }
  get("undo").onclick = () => {
    const activeBr = historyState && currentBranch(historyState);
    if (!activeBr?.entries.length) return;
    const wasAudition = Boolean(activeBr.current?.audition);
    const { history, restored } = undoState(historyState);
    historyState = history;
    applyRestored(restored, wasAudition);
  };
  get("redo").onclick = () => {
    const activeBr = historyState && currentBranch(historyState);
    if (!activeBr?.redo.length) return;
    const { history, restored } = redoState(historyState);
    historyState = history;
    applyRestored(restored, Boolean(restored?.audition));
  };
  get("branch-new").onclick = () => {
    if (!historyState) return;
    const idx = listBranches(historyState).length + 1;
    const name = prompt("Nom de la branche d’historique :", "variante-" + idx);
    if (!name || !name.trim()) return;
    try {
      historyState = createBranch(historyState, name.trim());
      syncBranches();
    } catch (err) {
      message(err.message);
    }
  };
  get("branch-select").onchange = e => {
    if (!historyState) return;
    try {
      const { history, restored } = switchBranch(historyState, e.target.value);
      historyState = history;
      applyRestored(restored, false);
    } catch (err) {
      message(err.message);
    }
  };
  get("influence-new").onclick = () => {
    selectedInfluence = null;
    populateInfluenceForm(influenceForm, null, selectedCycle());
    syncInfluences();
    syncOrbitGizmo();
  };
  get("influence-clear").onclick = () => {
    selectedInfluence = null;
    populateInfluenceForm(influenceForm, null, selectedCycle());
    syncInfluences();
    syncOrbitGizmo();
  };
  influenceForm.onsubmit = e => {
    e.preventDefault();
    try {
      const existing = (project.influences || []).find(i => i.id === influenceForm.elements.id.value.trim());
      const spec = readInfluenceForm(influenceForm, identifier, existing || null);
      selectedInfluence = spec.id;
      const next = upsertInfluence({ ...project, revision: 2 }, spec);
      commit(next);
    } catch (err) {
      message(err.message);
    }
  };
  influenceForm.elements.kind.addEventListener("change", () => syncInfluenceFieldVisibility(influenceForm));
  influenceForm.addEventListener("input", () => {
    syncInfluenceFieldVisibility(influenceForm);
    if (get("layer")?.value === "field_mask") paintLayer();
    if (viewport && ["3d", "caves"].includes(activeView)) {
      const e = influenceForm.elements;
      if (Number.isFinite(e.x.valueAsNumber) && Number.isFinite(e.z.valueAsNumber) && e.radius.valueAsNumber > 0) {
        viewport.setGizmo(e.x.valueAsNumber, e.z.valueAsNumber, e.radius.valueAsNumber, true, e.bearing.valueAsNumber);
      }
    }
  });
  if (get("influence-copy-mask")) {
    get("influence-copy-mask").onclick = () => {
      if (!selectedInfluence) { message("Sélectionnez d’abord une influence."); return; }
      const painted = project?.masks?.influence;
      if (!painted) { message("Peignez d’abord un masque d’influence."); return; }
      const current = (project.influences || []).find(i => i.id === selectedInfluence);
      if (!current) return;
      commit(upsertInfluence({ ...project, revision: 2 }, { ...current, mask: painted }));
      message("Masque copié sur l’influence sélectionnée.");
    };
  }
  if (get("rig-select")) {
    get("rig-select").onchange = () => {
      if (get("rig-apply")) get("rig-apply").disabled = !get("rig-select").value;
    };
  }
  if (get("rig-apply")) {
    get("rig-apply").onclick = () => {
      const rig = rigs.get(get("rig-select")?.value);
      if (!rig || !project) return;
      const next = structuredClone(project);
      next.revision = 2;
      next.total_cycles = rig.total_cycles ?? next.total_cycles;
      next.recipe = {
        ...next.recipe,
        model: rig.model || next.recipe.model || "workbench",
        substrate: rig.substrate ?? next.recipe.substrate ?? 0,
        sea_level: rig.sea_level === undefined ? next.recipe.sea_level : rig.sea_level,
        passes: [],
      };
      next.influences = structuredClone(rig.influences || []);
      next.view = { ...(next.view || {}), cycles: -1 };
      selectedInfluence = next.influences[0]?.id || null;
      commit(next);
      if (selectedInfluence) populateInfluenceForm(influenceForm, next.influences[0], 0);
      message("Rig « " + rig.title + " » appliqué.");
    };
  }
  let orbitPointerDown = null;
  get("orbit").addEventListener("pointerdown", e => {
    orbitPointerDown = e.button === 0 ? { x: e.clientX, y: e.clientY } : null;
  });
  get("orbit").addEventListener("pointerup", e => {
    if (!orbitPointerDown || e.button !== 0 || !viewport) return;
    const moved = Math.hypot(e.clientX - orbitPointerDown.x, e.clientY - orbitPointerDown.y);
    orbitPointerDown = null;
    if (moved > 5) return;
    const hit = viewport.pick(e.clientX, e.clientY);
    if (hit) {
      setPoint([hit.worldX, hit.worldZ]);
      if (selectedInfluence && activeTab === "influences") {
        influenceForm.elements.x.value = Math.round(hit.worldX);
        influenceForm.elements.z.value = Math.round(hit.worldZ);
        syncOrbitGizmo();
      }
    }
  });
  document.addEventListener("keydown", event => {
    if (!active || !(event.metaKey || event.ctrlKey) || event.altKey || document.querySelector("dialog[open]")) return;
    const key = event.key.toLowerCase();
    if (key === "s" && !event.shiftKey) {
      event.preventDefault();
      if (event.target === get("name")) get("name").blur();
      get("save").click();
      return;
    }
    if (!workspace.contains(event.target) || event.target.matches("input:not([data-mute-id]),textarea,select,[contenteditable=true]")
      || (key !== "z" && key !== "y")) return;
    event.preventDefault();
    get(key === "y" || event.shiftKey ? "redo" : "undo").click();
  });
  get("name").onchange = () => {
    const title = get("name").value.trim() || "Projet sans titre";
    if (title !== project.recipe.title) commit({ ...project, recipe: { ...project.recipe, title } });
  };
  for (const control of workspace.querySelectorAll("[data-project-tab]")) control.onclick = () => selectTab(control.dataset.projectTab);
  for (const control of workspace.querySelectorAll("[data-project-view]")) control.onclick = () => setView(control.dataset.projectView);
  function frameBrush() {
    if (!survey) return;
    const entry = findSelected();
    const location = entry?.path?.[0] ?? [entry?.x,entry?.z];
    const center = location.every(Number.isFinite) ? location : point;
    if (activeView === "map") mapNav.focus(center, entry?.radius || 12*survey.pitch);
    else if (orbitSurvey === rawSurvey) viewport?.frameCell(cell(survey,center), entry?.radius || 22*survey.pitch, entry?.form==="refuge");
  }
  get("frame-brush").onclick = frameBrush;

  get("new-event").onclick = () => {
    selected = null;
    eventForm();
    listEvents();
    showBudget();
    paintSoon();
  };
  get("place").onclick = () => setPlacing(placing === "start" ? null : "start");
  get("place-end").onclick = () => setPlacing(placing === "end" ? null : "end");
  get("motif-panel").addEventListener("toggle", () => {
    paintSoon();
    if (!get("motif-panel").open) return;
    motifCatalog ??= loadMotifs().catch(error => {
      motifCatalog = undefined;
      message(error.message);
    });
  });
  motifFields.motif.onchange = chooseMotif;
  motifForm.addEventListener("input", paintSoon);
  get("motif-probe").onclick = positionMotif;
  get("motif-file").onchange = async event => {
    const file = event.target.files[0];
    event.target.value = "";
    if (!file) return;
    try {
      if (file.size > 32768) throw Error("Fichier motif trop volumineux.");
      const motif = JSON.parse(await file.text());
      if (motif?.format !== "terrain-motif" || motif.revision !== 1 || typeof motif.title !== "string") {
        throw Error("Fichier de motif Iter Worldgen attendu.");
      }
      const key = identifier();
      registerMotif(key, motif);
      motifFields.motif.value = key;
      chooseMotif();
    } catch (error) {
      message(error.message);
    }
  };
  motifForm.onsubmit = async event => {
    event.preventDefault();
    const key = motifFields.motif.value;
    if (!motifs.has(key)) return;
    const version = validity;
    const startCycle = currentCycle, originalMode = mode;
    if (mode === "step" && !canStamp()) {
      message("Attendez le terrain à pleine résolution avant d’appliquer le motif.");
      return;
    }
    const placement = Object.fromEntries(["x", "z", "radius", "bearing", "intensity", "duration"]
      .map(name => [name, motifFields[name].valueAsNumber]));
    get("motif-append").disabled = true;
    try {
      const response = await jsonPost("/api/v1/compose", {
        motif: motifs.get(key).id === key ? key : motifs.get(key),
        variation: project.recipe.variation, ...placement
      });
      const recipe = await response.json();
      if (version !== validity || mode !== originalMode || mode === "step" && (startCycle !== currentCycle || !canStamp())) {
        throw Error("Le projet a changé pendant le placement. Réessayez.");
      }
      if (mode === "step") {
        await applyProcesses(recipe.passes);
        return;
      }
      appendPasses(recipe.passes);
    } catch (error) {
      message(error.message);
    } finally {
      get("motif-append").disabled = !motifs.has(motifFields.motif.value);
    }
  };
  eventFields.kind.onchange = () => {
    art.set(eventFields.kind.value);
    eventFieldsForKind();
    if (eventFields.strength.valueAsNumber > Number(eventFields.strength.max)) eventFields.strength.value = eventFields.strength.max;
    if (weatherKinds.has(eventFields.kind.value)) eventFields.strength.value = Math.max(1, Math.round(eventFields.strength.valueAsNumber));
    if (eventFields.radius.valueAsNumber < Number(eventFields.radius.min)) eventFields.radius.value = eventFields.radius.min;
    if (eventFields.radius.valueAsNumber > Number(eventFields.radius.max)) eventFields.radius.value = eventFields.radius.max;
    paintSoon();
  };
  form.addEventListener("input", paintSoon);
  function processFromForm() {
    const field = name => eventFields[name].valueAsNumber;
    const kind = eventFields.kind.value;
    const text = eventFields.caption.value.trim();
    const chapter = eventFields.chapter.value.trim();
    const base = { kind, ...(text && { caption: text }), ...(chapter && { chapter }) };
    const placement = { x: field("x"), z: field("z"), radius: field("radius"), bearing: field("bearing") };
    if (weatherKinds.has(kind)) return { ...base, ...placement, strength: field("strength") };
    if (kind === "excavate") {
      return { ...base, duration: field("cycles"), depth: field("depth"),
        ...(eventFields.resolution_m.value && {resolution_m:field("resolution_m")}),
        radius: placement.radius, path: excavationPath(findSelected()) };
    }
    return { ...base, ...placement, ...art.values(), ...(eventFields.resolution_m.value && {resolution_m:field("resolution_m")}), cycles: field("cycles"), strength: field("strength") };
  }

  function applyStep(location) {
    if (!canStamp()) {
      message("Affichez le terrain à pleine résolution et attendez la fin du calcul pour appliquer le geste.");
      return;
    }
    if (!form.reportValidity()) return;
    const process = processFromForm();
    if (location) {
      const [x, z] = location.map(Math.round);
      if (process.path) {
        const [startX, startZ] = process.path[0];
        process.path = process.path.map(([px, pz]) => [px + x - startX, pz + z - startZ]);
      } else {
        Object.assign(process, { x, z });
      }
    }
    return applyProcesses([process], location);
  }

  async function applyProcesses(processes, location) {
    let end = currentCycle;
    const additions = processes.map(process => {
      const stamp = { id: identifier(), at: end, process };
      end += duration(process);
      return stamp;
    });
    if (!additions.length) return;
    const start = currentCycle;
    const next = { ...project, strokes: [...project.strokes, ...additions], view: { ...project.view, cycles: end } };
    if (next.strokes.length > 32 || totalCycles(next) > 128) {
      message("Le projet accepte jusqu’à 32 gestes et 128 cycles.");
      return;
    }
    const job = {};
    renderJob = job;
    refreshActions();
    message("Application au cycle " + start + "…");
    try {
      const response = await runJob(job, { kind: "simulate", project: next, cycles: end, preview: false }, () => {});
      if (!response || job !== renderJob) return;
      const result = await response.json();
      if (job !== renderJob) return;
      const confirmed = result.survey ?? result;
      if (confirmed.preview || confirmed.cycle !== end || confirmed.total_cycles !== totalCycles(next)) {
        throw Error("Le moteur n’a pas confirmé le cycle demandé. Le terrain précédent reste affiché.");
      }
      if (location) point = location;
      selected = additions.at(-1).id;
      commit(next, confirmed);
      message("Application au cycle " + start + " · résultat au cycle " + end + ".");
    } catch (error) {
      if (job === renderJob && !job.canceled) message(error.message);
    } finally {
      if (job === renderJob) renderJob = undefined;
      refreshActions();
    }
  }

  form.onsubmit = e => {
    e.preventDefault();
    if (mode === "step") {
      applyStep();
      return;
    }
    const next = structuredClone(project);
    const process = processFromForm();
    if (findSelected()?.muted) process.muted = true;
    const editedStamp = next.strokes.find(stamp => stamp.id === selected);
    if (editedStamp) {
      editedStamp.process = process;
      if (totalCycles(next) <= 128) commit(next);
      else message("Le projet accepte jusqu’à 128 cycles.");
      return;
    }
    const isWeather = weatherKinds.has(process.kind);
    const timed = isWeather || process.kind === "excavate";
    const initiallyPlaced = next.recipe.events?.some(item => item.id === selected);
    const source = isWeather && initiallyPlaced ? "initial" : timed ? "events" : "passes";
    const entry = { ...process, id: selected ?? identifier() };
    if (source === "events") entry.cycle = eventFields.cycle.valueAsNumber;
    next.recipe.passes ??= [];
    const target = group(next, source);
    const index = target.findIndex(item => item.id === entry.id);
    if (index < 0) {
      for (const previous of ["initial", "passes", "events"]) {
        if (previous === source) continue;
        const other = group(next, previous);
        const oldIndex = other?.findIndex(item => item.id === entry.id) ?? -1;
        if (oldIndex >= 0) other.splice(oldIndex, 1);
      }
      target.push(entry);
    } else {
      target[index] = entry;
    }
    if ((next.recipe.passes?.length ?? 0) > 64 || next.events.length > 128 || totalCycles(next) > 512) {
      message("Le projet accepte jusqu’à 64 passes, 128 événements datés et 512 cycles.");
      return;
    }
    selected = entry.id;
    setPlacing(false);
    commit(next);
  };

  get("terrain-form").onsubmit = e => {
    e.preventDefault();
    const shape = grid(project);
    const next = structuredClone(project);
    const { width, height, pitch, seed, substrate, sea_level, floor, total_cycles } = terrainFields;
    if (!next.substrate) {
      Object.assign(next.recipe, { width: width.valueAsNumber, height: height.valueAsNumber, pitch: pitch.valueAsNumber, substrate: Number(substrate.value) });
      const newShape = grid(next);
      if (["width", "height", "pitch"].some(key => shape[key] !== newShape[key])) next.masks = {};
    }
    if (sea_level) {
      next.recipe.sea_level = sea_level.value === "" ? null : sea_level.valueAsNumber;
    }
    if (floor) {
      if (floor.value === "") delete next.floor;
      else if (Number.isFinite(floor.valueAsNumber)) next.floor = floor.valueAsNumber;
    }
    if (total_cycles) {
      if (total_cycles.value === "") delete next.total_cycles;
      else if (Number.isFinite(total_cycles.valueAsNumber)) {
        next.total_cycles = Math.max(0, Math.min(512, Math.trunc(total_cycles.valueAsNumber)));
      }
    }
    next.recipe.variation = seed.valueAsNumber;
    commit(next);
  };
  get("height-form").onsubmit = e => {
    e.preventDefault();
    const file = heightFields.file.files[0];
    if (!file) return;
    const token = ++operationToken;
    fileAction(async () => {
      const search = new URLSearchParams({ filename: file.name, pitch: heightFields.pitch.value });
      if (file.name.toLowerCase().endsWith(".png")) {
        search.set("min_height", heightFields.min_height.value);
        search.set("max_height", heightFields.max_height.value);
      }
      const result = await fetch("/api/v2/heightmap?" + search, { method: "POST", body: file }).then(successful);
      const { substrate } = await result.json();
      if (token !== operationToken) return;
      const { width, height, pitch, elevation, origin } = substrate;
      commit({ ...project, substrate: { elevation, origin }, masks: {},
        recipe: { ...project.recipe, model: "workbench", width, height, pitch } });
      heightFields.file.value = "";
    });
  };
  get("height-form").elements.file.onchange = () => {
    const png = heightFields.file.files[0]?.name.toLowerCase().endsWith(".png") ?? false;
    for (const name of ["min_height", "max_height"]) {
      heightFields[name].disabled = !png;
      heightFields[name].required = png;
    }
  };
  get("remove-height").onclick = () => {
    const { substrate, ...rest } = project;
    commit({ ...rest, masks: {} });
  };
  materialFields.material.onchange = syncMaterials;
  get("material-form").onsubmit = e => {
    e.preventDefault();
    const next = structuredClone(project);
    (next.recipe.materials ??= {})[materialFields.material.value] = {
      cohesion: materialFields.cohesion.valueAsNumber, weathering: materialFields.weathering.valueAsNumber
    };
    commit(next);
  };
  get("material-default").onclick = () => {
    const next = structuredClone(project);
    delete next.recipe.materials[materialFields.material.value];
    commit(next);
  };

  get("mask-kind").onchange = get("mask-tool").onchange = () => {
    endStroke(false);
    if (get("mask-tool").value === "features") setView("map");
    syncMasks();
    paintSoon();
  };
  get("mask-radius").oninput = () => {
    get("mask-radius-label").textContent = get("mask-radius").value + " m";
    paintSoon();
  };
  get("mask-import").onsubmit = e => {
    e.preventDefault();
    const input = e.currentTarget.elements.file, file = input.files[0];
    if (!file || busyWithFile) return;
    const kind = get("mask-kind").value, version = validity, token = ++operationToken;
    const { width, height } = grid(project);
    fileAction(async () => {
      const search = new URLSearchParams({ filename: file.name, width, height });
      const response = await fetch("/api/v2/mask?" + search, { method: "POST", body: file }).then(successful);
      const { mask } = await response.json();
      if (token !== operationToken) return;
      if (version !== validity || kind !== get("mask-kind").value) {
        throw Error("Le projet ou le masque sélectionné a changé pendant l’importation. Réessayez.");
      }
      get("mask-tool").value = "paint";
      if (project.masks?.[kind] !== mask) commit({ ...project, masks: { ...project.masks, [kind]: mask } });
      else { syncMasks(); paintSoon(); }
      input.value = "";
      message("Masque importé · " + file.name);
    });
  };
  get("mask-clear").onclick = () => {
    const kind = get("mask-kind").value;
    if (project.masks[kind]) {
      const next = structuredClone(project);
      delete next.masks[kind];
      commit(next);
    }
  };
  map.addEventListener("pointerdown", e => {
    if (!survey || !e.isPrimary || e.button !== 0) return;
    const location = mapNav.world(e);
    if (cell(grid(project), location) < 0) return;
    if (mode === "step" && brushArmed && activeTab === "events") {
      applyStep(location);
      return;
    }
    if (activeTab !== "masks" || get("mask-tool").value === "features") {
      setPoint(location);
      return;
    }
    map.setPointerCapture(e.pointerId);
    hover = location;
    startStroke(location, e.pointerId);
    paintSoon();
  });
  map.addEventListener("pointermove", e => {
    if (!survey || !(activeTab === "masks" || activeTab === "events" && brushArmed) || !e.isPrimary) return;
    hover = mapNav.world(e);
    if (stroke?.pointer === e.pointerId) continueStroke(hover);
    paintSoon();
  });
  map.addEventListener("pointerup", e => {
    if (stroke?.pointer === e.pointerId) endStroke(true);
  });
  map.addEventListener("lostpointercapture", e => {
    if (stroke?.pointer === e.pointerId) endStroke(false);
  });
  map.addEventListener("pointerleave", () => {
    hover = undefined;
    paintSoon();
  });
  map.addEventListener("keydown", e => {
    if (!survey) return;
    if (e.key === "Enter") {
      e.preventDefault();
      if (activeTab === "masks" && get("mask-tool").value !== "features") {
        startStroke(point, null);
        endStroke(true);
      } else if (mode === "step" && brushArmed && activeTab === "events") {
        applyStep(point);
      } else setPoint(point);
      return;
    }
    const direction = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!direction) return;
    e.preventDefault();
    setPoint(point.map((value, i) => value + direction[i] * survey.pitch * (e.shiftKey ? 10 : 1)));
  });
  function stopPlayback() {
    if (playTimer !== null) {
      clearInterval(playTimer);
      playTimer = null;
    }
    if (get("play")) get("play").setAttribute("aria-pressed", "false");
  }
  function stepCycle(delta) {
    const total = totalCycles(project);
    if (total <= 0) return false;
    const cur = project.view.cycles < 0 ? total : Math.min(project.view.cycles, total);
    const next = Math.max(0, Math.min(total, cur + delta));
    if (next === cur && delta > 0) return false;
    updateView({ cycles: next });
    labelCycle();
    queueSample(40);
    return next < total;
  }
  if (get("play")) {
    get("play").onclick = () => {
      if (playTimer !== null) {
        stopPlayback();
        return;
      }
      const total = totalCycles(project);
      if (total <= 0) return;
      if (selectedCycle() >= total) {
        updateView({ cycles: 0 });
        labelCycle();
      }
      get("play").setAttribute("aria-pressed", "true");
      playTimer = setInterval(() => {
        if (!renderJob && !stepCycle(1)) stopPlayback();
      }, 650);
    };
  }
  if (get("step-start")) {
    get("step-start").onclick = () => {
      stopPlayback();
      updateView({ cycles: 0 });
      labelCycle();
      queueSample(40);
    };
  }
  if (get("step-back")) get("step-back").onclick = () => { stopPlayback(); stepCycle(-1); };
  if (get("step-1")) get("step-1").onclick = () => { stopPlayback(); stepCycle(1); };
  if (get("step-5")) get("step-5").onclick = () => { stopPlayback(); stepCycle(5); };
  if (get("clip-z")) {
    get("clip-z").oninput = () => viewport?.setClipZ(get("clip-z").valueAsNumber / 100);
  }
  get("playhead").oninput = () => {
    stopPlayback();
    updateView({ cycles: Number(get("playhead").value) });
    labelCycle();
    queueSample(160);
  };
  if (get("preview")) get("preview").onchange = () => queueSample();
  get("layer").onchange = () => {
    comparison = undefined;
    updateView({ layer: get("layer").value });
    paintLayer();
    refreshActions();
    message("");
  };
  compareForm.onsubmit = async e => {
    e.preventDefault();
    clearTimeout(sampleTimer);
    cancel(renderJob);
    const job = {};
    renderJob = job;
    const payload = renderBody("compare", { start: compareForm.elements.start.valueAsNumber });
    message("Comparaison des deux cycles…");
    refreshActions();
    try {
      const response = await runJob(job, payload, () => {});
      if (!response || job !== renderJob) return;
      const report = await response.json();
      if (job !== renderJob) return;
      if (needsSample || !survey || survey.width !== report.width || survey.height !== report.height) {
        const exact = await runJob(job, { ...payload, kind: "simulate", preview: false }, () => {});
        if (!exact || job !== renderJob) return;
        const result = await exact.json();
        if (job !== renderJob) return;
        showSurvey(result.survey ?? result, report.end);
        needsSample = false;
        showBudget();
        validProject = true;
      }
      comparison = report;
      setView("map");
      paintLayer();
      message("Cycles " + report.start + " → " + report.end + " · " + whole.format(report.affected_m2)
        + " m² modifiés · +" + whole.format(report.raised_m3) + " m³ / −" + whole.format(report.lowered_m3)
        + " m³ · vert : gain, ocre : perte");
    } catch (error) {
      if (job === renderJob && !job.canceled) message(error.message);
    } finally {
      if (job === renderJob) renderJob = undefined;
      refreshActions();
    }
  };
  new ResizeObserver(paintSoon).observe(map);
  mountDock(workspace, {
    onResize() {
      paintSoon();
      viewport?.resize();
    },
    onThemeChange() {
      paintSoon();
      viewport?.resize();
    },
    onShortcut(action, arg) {
      if (!active || !project) return;
      if (action === "play") get("play")?.click();
      else if (action === "step") { stopPlayback(); stepCycle(arg); }
      else if (action === "view") setView(arg);
      else if (action === "frame") frameBrush();
      else if (action === "brush" && mode === "step") {
        if (activeTab !== "events") selectTab("events");
        setBrush(!brushArmed);
      }
    },
  });
  toggle(true).catch(error => message(error.message));
}

if (typeof document !== "undefined" && document.getElementById("project-workspace")) {
  mountProjectStudio();
}
