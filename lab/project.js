import { cell, draw, frame, growthLayers, paint, section, unpack } from "./map.js";
import { operations } from "./sculpt.js";

const get = id => document.getElementById("project-" + id);
const format = "iter-worldgen-project";
const precision = new Intl.NumberFormat("fr", { maximumFractionDigits: 1 });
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
  return baseCycles(project) + project.strokes.reduce((total, stroke) => total + duration(stroke.process), 0);
}

// Each insertion addresses the timeline as it stood when that stroke was recorded.
// Keep later strokes attached to the preceding surviving tick when the recipe is edited.
function retimeStrokes(previous, next) {
  if (!next.strokes.length) return;
  const baseTicks = document => {
    const ticks = [];
    for (const pass of document.recipe.passes || []) {
      for (let i = 0; i < Math.min(48, pass.cycles); i++) ticks.push(pass.id + "/" + i);
    }
    const total = Math.min(128, baseCycles(document));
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
  if (source.format !== format || source.revision !== 1 || !source.recipe || typeof source.recipe !== "object") {
    throw Error("Projet Iter Worldgen attendu.");
  }
  source.events ??= [];
  source.strokes ??= [];
  source.masks ??= {};
  source.view ??= {};
  const ids = new Set();
  if (!Array.isArray(source.strokes) || source.strokes.length > 32 || source.strokes.some(stamp =>
    !Number.isInteger(stamp?.at) || stamp.at < 0 || stamp.at > 128 || !Object.hasOwn(palette, stamp.process?.kind)
    || !Number.isInteger(duration(stamp.process)) || duration(stamp.process) < 1 || duration(stamp.process) > 48)) {
    throw Error("Les gestes du projet sont invalides.");
  }
  for (const entry of [...(source.recipe.events || []), ...(source.recipe.passes || []), ...source.events, ...source.strokes]) {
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

function storage() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("iter-worldgen-studio", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("projects");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function recover() {
  const database = await storage();
  try {
    return await new Promise((resolve, reject) => {
      const reading = database.transaction("projects").objectStore("projects").get("recovery");
      reading.onsuccess = () => resolve(reading.result);
      reading.onerror = () => reject(reading.error);
    });
  } finally {
    database.close();
  }
}

async function remember(project) {
  const database = await storage();
  try {
    await new Promise((resolve, reject) => {
      const transaction = database.transaction("projects", "readwrite");
      transaction.objectStore("projects").put(project, "recovery");
      transaction.oncomplete = resolve;
      transaction.onerror = () => reject(transaction.error);
      transaction.onabort = () => reject(transaction.error);
    });
  } finally {
    database.close();
  }
}

async function successful(response) {
  if (!response.ok) {
    const detail = await response.text();
    let value;
    try {
      value = JSON.parse(detail);
    } catch {}
    throw Error(value?.error || value?.message || detail || "Requête interrompue.");
  }
  return response;
}

function jsonPost(path, body) {
  return fetch(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }).then(successful);
}

function sleep(ms) {
  return new Promise(resolve => setTimeout(resolve, ms));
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

export function mountProjectStudio({ legacyRecipe, download }) {
  const workspace = get("workspace");
  const map = get("map");
  const form = get("event-form");
  const eventFields = form.elements;
  const compareForm = get("compare-form");
  const terrainFields = get("terrain-form").elements;
  const heightFields = get("height-form").elements;
  const materialFields = get("material-form").elements;
  const motifForm = get("motif-form");
  const motifFields = motifForm.elements;
  const scenes = new Map();
  const motifs = new Map();
  let project, rawSurvey, survey, raster, comparison, viewport, orbitSurvey, orbitMesh, pendingViewport, currentScene;
  let activeTab = "events", activeView = "map", point = [0, 0], currentCycle = -1;
  let undo = [], redo = [], selected = null, placing = null, stroke, hover;
  let renderJob, exportJob, sampleTimer, drawFrame, saveTimer, operationToken = 0;
  let busyWithFile = false, validProject = false, active = false, needsSample = true;
  let sceneCatalog;
  let motifCatalog;
  let lastSaved = Promise.resolve();
  let activeMaskImage = null;
  let validity = 0;
  let mode = "step", brushArmed = false;

  for (const [kind, [label]] of Object.entries(palette)) eventFields.kind.add(new Option(label, kind));
  for (const [name, [label]] of Object.entries(materials)) materialFields.material.add(new Option(label, name));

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

  function autosave() {
    clearTimeout(saveTimer);
    if (!validProject || !project) return;
    const snapshot = project;
    saveTimer = setTimeout(() => {
      lastSaved = lastSaved.catch(() => {}).then(() => remember(snapshot));
      lastSaved.catch(() => {
        if (project === snapshot && active) message("Récupération automatique indisponible. Enregistrez le projet pour le conserver.");
      });
    }, 350);
  }

  function updateView(updates) {
    project = { ...project, view: { ...project.view, ...updates } };
    autosave();
  }

  function refreshActions() {
    get("undo").disabled = !undo.length;
    get("redo").disabled = !redo.length;
    get("save").disabled = !project || busyWithFile;
    get("export").disabled = !project || Boolean(exportJob) || busyWithFile;
    get("cancel").hidden = !renderJob && !exportJob;
    get("open").disabled = busyWithFile;
    get("run-pipeline").disabled = !project || busyWithFile || Boolean(renderJob?.fullPipeline);
    get("download-recipe").disabled = !project || busyWithFile;
    get("event-submit").disabled = mode === "step" ? !canStamp() : !project || project.recipe.passes == null;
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

  function cancel(job) {
    if (!job) return;
    job.canceled = true;
    if (job.id) fetch("/api/v2/jobs/" + encodeURIComponent(job.id), { method: "DELETE" }).catch(() => {});
  }

  async function runJob(job, body, progress) {
    const started = await (await jsonPost("/api/v2/jobs", body)).json();
    if (!started.id) throw Error("Le calcul n’a pas reçu d’identifiant.");
    job.id = started.id;
    if (job.canceled) {
      cancel(job);
      return null;
    }
    const route = "/api/v2/jobs/" + encodeURIComponent(job.id);
    while (!job.canceled) {
      const state = await (await fetch(route).then(successful)).json();
      if (state.status === "succeeded") return fetch(route + "/result").then(successful);
      if (state.status === "failed") throw Error(state.error || "Calcul interrompu.");
      if (state.status === "cancelled") return null;
      if (typeof state.progress === "number") progress(state.progress * 100);
      await sleep(180);
    }
    return null;
  }

  function labelCycle() {
    const total = totalCycles(project);
    const cycles = project.view.cycles ?? -1;
    const requested = cycles < 0 ? total : Math.min(cycles, total);
    const shown = currentCycle >= 0 && currentCycle !== requested ? " · affiché " + currentCycle : "";
    get("playhead").max = total;
    get("playhead").value = requested;
    get("playhead").disabled = total === 0;
    get("cycle").textContent = requested + " / " + total + shown;
    compareForm.elements.start.max = requested;
    if (compareForm.elements.start.valueAsNumber > requested) compareForm.elements.start.value = requested;
  }

  function showSurvey(result, expectedCycle) {
    rawSurvey = result;
    survey = unpack({ ...result });
    if (project.recipe.passes == null && Array.isArray(result.recipe?.passes) && !result.preview) {
      project = normalize({ ...project, recipe: { ...project.recipe, passes: result.recipe.passes } });
      listEvents();
      eventForm(findSelected());
    }
    currentCycle = result.cycle ?? expectedCycle;
    if (cell(survey, point) < 0) point = survey.origin.map((start, axis) => start + (axis ? survey.height : survey.width) * survey.pitch * 0.5);
    paintLayer();
    if (activeView === "3d" || activeView === "caves") updateOrbit();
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
      if (fullPipeline) updateView({ cycles: -1 });
      showSurvey(current, target);
      needsSample = false;
      showBudget();
      if (version === validity && !current.preview) {
        validProject = true;
        autosave();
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

  function selectTab(name) {
    activeTab = name;
    hover = undefined;
    for (const control of workspace.querySelectorAll("[data-project-tab]")) {
      const selectedTab = control.dataset.projectTab === name;
      control.setAttribute("aria-pressed", String(selectedTab));
      get(control.dataset.projectTab).hidden = !selectedTab;
    }
    if (name !== "events") {
      setPlacing(false);
      setBrush(false);
    }
    if (name === "masks") {
      get("stroke-help").textContent = get("mask-kind").value === "influence"
        ? "Le pinceau atténue les processus. La gomme rétablit leur intensité."
        : "Tracez sur la carte pour protéger le terrain.";
      setView("map");
    }
    if (name === "scenes") loadScenes();
    paintSoon();
  }

  async function setView(name) {
    activeView = name;
    for (const control of workspace.querySelectorAll("[data-project-view]")) {
      control.setAttribute("aria-pressed", String(control.dataset.projectView === name));
    }
    const orbit = name === "3d" || name === "caves";
    map.hidden = name !== "map";
    get("orbit").hidden = !orbit;
    get("cut").hidden = name !== "section";
    get("orbit-status").hidden = true;
    if (orbit) {
      try {
        pendingViewport ??= import("./terrain3d.js").then(({ createTerrainViewport }) => createTerrainViewport(get("orbit")));
        viewport = await pendingViewport;
        if (!["3d", "caves"].includes(activeView)) return;
        updateOrbit();
        viewport.resize();
      } catch {
        if (!["3d", "caves"].includes(activeView)) return;
        get("orbit-status").textContent = "La vue 3D nécessite WebGL 2. La carte et la coupe restent disponibles.";
        get("orbit-status").hidden = false;
      }
    }
    paintSoon();
  }

  function updateOrbit() {
    if (!viewport) return;
    const caves = activeView === "caves";
    viewport.setMode(caves ? "caves" : "surface");
    if (rawSurvey && rawSurvey !== orbitSurvey) {
      orbitMesh = viewport.setSurvey(rawSurvey);
      orbitSurvey = rawSurvey;
    }
    get("orbit-status").textContent = "Les cavités de ce cycle seront visibles ici.";
    get("orbit-status").hidden = !caves || Boolean(orbitMesh?.hasCaves);
  }

  function overlayMask() {
    const kind = get("mask-kind").value;
    const shape = grid(project);
    const value = project.masks[kind];
    const buffer = stroke?.kind === kind ? stroke.values : value;
    if (!buffer) return;
    if (!activeMaskImage || activeMaskImage.buffer !== buffer || stroke) {
      const image = document.createElement("canvas");
      image.width = shape.width;
      image.height = shape.height;
      const context = image.getContext("2d");
      const pixels = context.createImageData(shape.width, shape.height);
      const source = typeof buffer === "string" ? bytes(buffer) : buffer;
      const color = kind === "protection" ? [245, 180, 59] : [187, 105, 226];
      for (let i = 0; i < source.length; i++) {
        const opacity = kind === "protection" ? (source[i] ? 104 : 0) : (255 - source[i]) * 0.46;
        const offset = i * 4;
        pixels.data[offset] = color[0];
        pixels.data[offset + 1] = color[1];
        pixels.data[offset + 2] = color[2];
        pixels.data[offset + 3] = opacity;
      }
      context.putImageData(pixels, 0, 0);
      activeMaskImage = { buffer, image };
    }
    const position = frame(map, survey);
    const [left, top] = position.point(...shape.origin);
    map.getContext("2d").drawImage(activeMaskImage.image, left, top,
      shape.width * shape.pitch * position.ppm, shape.height * shape.pitch * position.ppm);
  }

  function redraw() {
    if (!survey || !raster || !active) return;
    const index = cell(survey, point);
    if (activeView === "section" && index >= 0) {
      section(get("cut"), survey, index, 0, { seaFillsCaves: false, showSurfaceWater: true });
    }
    if (activeView === "map") {
      const draft = { x: eventFields.x.valueAsNumber, z: eventFields.z.valueAsNumber,
        bearing: eventFields.bearing.valueAsNumber, radius: eventFields.radius.valueAsNumber, kind: "sculpt" };
      const entry = findSelected();
      const location = entry?.path?.[0] ?? [entry?.x, entry?.z];
      const mark = activeTab === "events" && entry?.radius && !placing && location.every(Number.isFinite)
        ? { ...entry, x: location[0], z: location[1], bearing: entry.bearing || 0, kind: "sculpt" } : null;
      const marker = brushArmed && hover ? { ...draft, x: hover[0], z: hover[1], bearing: draft.bearing || 0 } : draft;
      const preview = activeTab === "events" && (placing || brushArmed && hover) && marker.radius > 0
        && [marker.x, marker.z, marker.bearing].every(Number.isFinite) ? marker : null;
      const motif = {
        x: motifFields.x.valueAsNumber, z: motifFields.z.valueAsNumber, radius: motifFields.radius.valueAsNumber,
        bearing: motifFields.bearing.valueAsNumber, kind: "sculpt"
      };
      const motifPreview = activeTab === "events" && get("motif-panel").open && motifFields.motif.value
        && [motif.x, motif.z, motif.radius, motif.bearing].every(Number.isFinite) ? motif : null;
      draw(map, survey, raster, -1, point, mark ? [mark] : [], preview || motifPreview);
      if (activeTab === "events" && eventFields.kind.value === "excavate") {
        const path = excavationPath(entry);
        if (path.every(position => position.every(Number.isFinite))) drawPath(path);
      }
      if (activeTab === "masks") {
        overlayMask();
        if (hover) {
          const position = frame(map, survey);
          const context = map.getContext("2d");
          context.beginPath();
          context.arc(...position.point(...hover), Number(get("mask-radius").value) * position.ppm, 0, 2 * Math.PI);
          context.strokeStyle = "#fff3c7";
          context.lineWidth = 2;
          context.stroke();
        }
      }
    }
    if (index >= 0) {
      const { elevation, water } = survey;
      const layer = get("layer").value;
      get("probe").textContent = "X " + whole.format(point[0]) + " m · Z " + whole.format(point[1]) + " m · Altitude "
        + precision.format(elevation[index]) + " m · Eau " + precision.format(water?.[index] ?? 0) + " m"
        + (growthLayers[layer] ? " · " + growthLayers[layer].name + " "
          + (survey[layer]?.[index] ?? 0).toLocaleString("fr", {maximumFractionDigits: 2}) + " m d’épaisseur équivalente" : "");
    }
  }

  function drawPath(path) {
    const transform = frame(map, survey);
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
    raster = paint(source, displaysComparison ? "sculpt" : get("layer").value, 315);
    paintSoon();
  }

  function replace(next, reset = false, scene, confirmedSurvey) {
    project = next;
    validity++;
    validProject = false;
    clearTimeout(saveTimer);
    if (reset) {
      undo = [];
      redo = [];
      selected = null;
      rawSurvey = undefined;
      survey = undefined;
      raster = undefined;
      currentCycle = -1;
      const shape = grid(project);
      point = scene?.probe ?? shape.origin.map((value, i) => value + shape.pitch * (i === 0 ? shape.width : shape.height) / 2);
      compareForm.elements.start.value = scene?.compare?.start ?? 0;
      setPlacing(false);
      setBrush(false);
      map.getContext("2d").clearRect(0, 0, map.width, map.height);
      get("cut").getContext("2d").clearRect(0, 0, get("cut").width, get("cut").height);
      get("probe").textContent = "—";
      setView("map");
      viewport?.reset();
      orbitSurvey = undefined;
      orbitMesh = undefined;
    }
    syncAll();
    if (confirmedSurvey) {
      comparison = undefined;
      showSurvey(confirmedSurvey, confirmedSurvey.cycle);
      needsSample = false;
      validProject = true;
      showBudget();
      autosave();
      refreshActions();
    } else if (mode === "pipeline") {
      invalidateSurvey();
      if (project.recipe.passes == null) queueSample(0, { initial: true });
      else message("Recette prête. Exécutez-la pour actualiser le terrain.");
    } else {
      queueSample();
    }
  }

  function commit(next, confirmedSurvey) {
    if (!confirmedSurvey && next.strokes?.length) retimeStrokes(project, next);
    undo.push(project);
    if (undo.length > 40) undo.shift();
    redo = [];
    replace(next, false, undefined, confirmedSurvey);
  }

  function syncTerrain() {
    const shape = grid(project);
    terrainFields.width.value = shape.width;
    terrainFields.height.value = shape.height;
    terrainFields.pitch.value = shape.pitch;
    terrainFields.seed.value = project.recipe.variation;
    terrainFields.substrate.value = project.recipe.substrate ?? 0;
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
      info.append(" ", detail);
      row.append(info);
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
    const values = Object.entries(labels).filter(([key]) => budget[key] > 0)
      .map(([key, label]) => label + " " + precision.format(budget[key]) + " m³");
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
    eventFields.strength.disabled = excavation;
    eventFields.strength.required = !excavation;
    eventFields.strength.max = isWeather ? 5 : 8;
    eventFields.strength.min = isWeather ? 1 : 0.1;
    eventFields.strength.step = isWeather ? 1 : "any";
    eventFields.radius.min = isWeather ? 80 : excavation ? 0.5 : globalKinds.has(kind) ? 0 : 40;
    eventFields.radius.max = isWeather ? 640 : 1600;
    eventFields.radius.step = excavation ? "any" : 1;
    eventFields.bearing.disabled = excavation;
    eventFields.bearing.required = !excavation;
    for (const name of ["x", "z", "radius"]) eventFields[name].required = true;
    get("event-help").textContent = palette[kind][1] + (globalKinds.has(kind) ? " Un rayon de 0 agit sur tout le domaine." : "")
      + (initialWeather ? " Le climat initial s’applique à la formation du substrat." : "");
  }

  function eventForm(entry) {
    const [x, z] = point.map(Math.round);
    const defaults = { kind: "vent", caption: "", chapter: "", cycles: 12, strength: 3, x, z, radius: 240, bearing: 0,
      cycle: Math.min(totalCycles(project), Math.max(0, Number(get("playhead").value))), depth: 12, end_x: x + 120, end_z: z };
    const merged = { ...defaults, ...entry };
    if (entry?.kind === "excavate") {
      const start = entry.path?.[0] ?? [entry.x ?? x, entry.z ?? z];
      const length = entry.length ?? 120;
      const bearing = (entry.bearing ?? 0) * Math.PI / 180;
      const end = entry.path?.at(-1) ?? [start[0] + Math.sin(bearing) * length, start[1] - Math.cos(bearing) * length];
      Object.assign(merged, { x: Math.round(start[0]), z: Math.round(start[1]), end_x: Math.round(end[0]), end_z: Math.round(end[1]), cycles: entry.duration || 1 });
    }
    for (const key of Object.keys(defaults)) eventFields[key].value = merged[key];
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
    if (placing) setView("map");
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
        const falloff = Math.min(1, (radius - distance) / (radius * 0.4));
        next = value === 0 ? Math.min(values[index], Math.round(255 * (1 - falloff))) : Math.max(values[index], Math.round(255 * falloff));
      }
      if (values[index] === next) continue;
      values[index] = next;
      stroke.changed = true;
    }
  }

  function startStroke(location, pointer) {
    const shape = grid(project);
    const kind = get("mask-kind").value;
    const erase = get("mask-tool").value === "erase";
    const existing = project.masks[kind];
    const values = existing ? bytes(existing) : new Uint8Array(shape.width * shape.height).fill(kind === "influence" ? 255 : 0);
    const value = kind === "protection" ? (erase ? 0 : 255) : (erase ? 255 : 0);
    stroke = { shape, kind, value, values, previous: location, radius: Number(get("mask-radius").value), pointer, changed: false };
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

  function locationOnMap(event) {
    const bounds = map.getBoundingClientRect();
    return frame(map, survey).world(event.clientX - bounds.left, event.clientY - bounds.top);
  }

  async function loadScene(id) {
    const token = ++operationToken;
    const list = loadScenes();
    const response = await fetch("/api/v2/scenes/" + encodeURIComponent(id)).then(successful);
    const document = await response.json();
    await list;
    if (token !== operationToken) return;
    const next = normalize(document.project ?? document);
    currentScene = id;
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
      list.append(card);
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
      if (input?.format === "terrain-motif") {
        const composed = await jsonPost("/api/v1/compose", { motif: input });
        document = fromRecipe(await composed.json());
      } else if (input?.format === format) {
        document = input;
      } else if (input?.format === "terrain-passes" && Array.isArray(input.passes)) {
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
      } else if (input?.recipe?.model || input?.model) {
        document = fromRecipe(input.recipe ?? input);
      } else {
        throw Error("Ce fichier ne contient ni projet, ni recette, ni motif de terrain.");
      }
    } else {
      const response = await fetch("/api/v2/project/open", { method: "POST", body: file }).then(successful);
      const data = await response.json();
      document = data.project ?? data;
    }
    if (token !== operationToken) return;
    currentScene = undefined;
    replace(normalize(document), true);
  }

  function appendPasses(additions) {
    if (!additions.length) return;
    if (project.recipe.passes == null) throw Error("Attendez le chargement des passes initiales.");
    const added = additions.map(pass => ({ ...pass, id: identifier() }));
    const passes = [...project.recipe.passes, ...added];
    const next = { ...project, recipe: { ...project.recipe, passes } };
    if (passes.length > 20 || totalCycles(next) > 128) {
      throw Error("Le projet accepte jusqu’à 20 passes et 128 cycles.");
    }
    selected = added[0].id;
    commit(next);
  }

  async function toggle(show) {
    active = show;
    workspace.hidden = !show;
    get("files").hidden = !show;
    document.getElementById("legacy-workspace").hidden = show;
    document.getElementById("legacy-files").hidden = show;
    get("toggle").textContent = show ? "Atelier classique" : "Projets";
    get("toggle").setAttribute("aria-pressed", String(show));
    if (!show) {
      clearTimeout(sampleTimer);
      cancel(renderJob);
      renderJob = undefined;
      return;
    }
    if (project) {
      if (needsSample && mode === "step") queueSample();
      paintSoon();
      refreshActions();
      return;
    }
    let recovered;
    try {
      recovered = await recover();
    } catch {
      // The workbench still supports manual project files in private browsing.
    }
    if (!active || project) return;
    const route = new URLSearchParams(location.search);
    const requestedScene = route.get("project");
    if (requestedScene) {
      try {
        await loadScene(requestedScene);
        return;
      } catch (error) {
        message(error.message);
      }
    }
    replace(normalize(recovered ?? fromRecipe(route.has("project") ? undefined : legacyRecipe())), true);
  }

  get("toggle").onclick = () => toggle(!active).catch(error => message(error.message));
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
    currentScene = undefined;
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
      autosave();
      message("Projet enregistré.");
    }
  });
  get("export").onclick = async () => {
    const job = {};
    exportJob = job;
    refreshActions();
    const payload = renderBody("export", { start: compareForm.elements.start.valueAsNumber || 0 });
    const name = slug(payload.project.recipe.title) + "-dcc.zip";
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
        autosave();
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
  get("undo").onclick = () => {
    if (!undo.length) return;
    redo.push(project);
    replace(undo.pop());
  };
  get("redo").onclick = () => {
    if (!redo.length) return;
    undo.push(project);
    replace(redo.pop());
  };
  workspace.addEventListener("keydown", event => {
    if (!(event.metaKey || event.ctrlKey) || event.altKey || event.target.matches("input,textarea,select") || event.key.toLowerCase() !== "z") return;
    event.preventDefault();
    get(event.shiftKey ? "redo" : "undo").click();
  });
  get("name").onchange = () => {
    const title = get("name").value.trim() || "Projet sans titre";
    if (title !== project.recipe.title) commit({ ...project, recipe: { ...project.recipe, title } });
  };
  for (const control of workspace.querySelectorAll("[data-project-tab]")) control.onclick = () => selectTab(control.dataset.projectTab);
  for (const control of workspace.querySelectorAll("[data-project-view]")) control.onclick = () => setView(control.dataset.projectView);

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
        radius: placement.radius, path: excavationPath(findSelected()) };
    }
    return { ...base, ...placement, cycles: field("cycles"), strength: field("strength") };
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
    if ((next.recipe.passes?.length ?? 0) > 20 || next.events.length > 32 || totalCycles(next) > 128) {
      message("Le projet accepte jusqu’à 20 passes, 32 événements datés et 128 cycles.");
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
    const { width, height, pitch, seed, substrate } = terrainFields;
    if (!next.substrate) {
      Object.assign(next.recipe, { width: width.valueAsNumber, height: height.valueAsNumber, pitch: pitch.valueAsNumber, substrate: Number(substrate.value) });
      const newShape = grid(next);
      if (["width", "height", "pitch"].some(key => shape[key] !== newShape[key])) next.masks = {};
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

  get("mask-kind").onchange = () => {
    activeMaskImage = null;
    get("stroke-help").textContent = get("mask-kind").value === "influence"
      ? "Le pinceau atténue les processus. La gomme rétablit leur intensité."
      : "Tracez sur la carte pour protéger le terrain.";
    paintSoon();
  };
  get("mask-radius").oninput = () => {
    get("mask-radius-label").textContent = get("mask-radius").value + " m";
    paintSoon();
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
    const location = locationOnMap(e);
    if (cell(grid(project), location) < 0) return;
    if (mode === "step" && brushArmed && activeTab === "events") {
      applyStep(location);
      return;
    }
    if (activeTab !== "masks") {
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
    hover = locationOnMap(e);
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
      if (activeTab === "masks") {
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
  get("playhead").oninput = () => {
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
        autosave();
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
  if (new URLSearchParams(location.search).has("project")) toggle(true).catch(error => message(error.message));
}
