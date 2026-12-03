// Influence inspector helpers and diagnostic summaries.

export const DERIVED_FIELDS = [
  ["", "Aucun filtre (tout le rayon)"],
  ["elevation", "Altitude (m)"],
  ["slope", "Pente (°)"],
  ["water_depth", "Profondeur d’eau (m)"],
  ["moisture", "Humidité locale"],
  ["habitat", "Habitabilité écologique"],
  ["canopy_shade", "Ombrage de canopée"],
  ["soil_thickness", "Épaisseur de sol (m)"],
  ["lava_thickness", "Épaisseur de lave (m)"],
  ["regolith", "Altération / Régolithe"],
  ["insolation", "Ensoleillement (0–1)"],
  ["snow_depth", "Neige / Glace (m)"],
  ["wetness", "Saturation hydrique (0–1)"],
];

export const COUPLED_INFLUENCE_KINDS = {
  spring: "Source et rivière (écoulement & delta)",
  drain: "Évaporation & drainage ouvert",
  dam: "Barrage d’impoundment",
  weather: "Altération stratigraphique de corniche",
  snow: "Accumulation & fonte nivale",
  glacier: "Glacier alpin (creusement en auge & moraine)",
  wildfire: "Incendie poussé par le vent",
  storm_surge: "Onde de tempête littorale",
  seismic_fatigue: "Fatigue sismique et déstabilisation",
  quarry: "Carrière en gradins",
  wall: "Muraille / enceinte maçonnée",
  scatter: "Habillage naturel (blocs, bois mort, roseaux)",
  orographic_rain: "Pluie orographique (ombre pluviométrique)",
  coastal_drift: "Dérive littorale (érosion & dépôt)",
  rock_collapse: "Effondrement de voûte karstique",
  rain: "Pluie dirigée",
  ash: "Panache de cendres",
  excavate: "Excavation locale",
};

export const PROCESS_GROUPS = [
  {
    id: "hydro",
    label: "Hydrologie & Climat",
    kinds: ["runoff", "spring", "drain", "dam", "orographic_rain", "rain", "snow", "glacier", "storm_surge", "coastal_drift", "beach", "wind"],
  },
  {
    id: "geo",
    label: "Tectonique & Géologie",
    kinds: ["uplift", "subsidence", "fold", "fault", "vent", "lava", "ash", "talus", "weather", "seismic_fatigue", "rock_collapse", "quarry", "excavate", "dune", "crystal"],
  },
  {
    id: "eco",
    label: "Écologie & Flore",
    kinds: ["forest", "succession", "meadow", "flowers", "mycelium", "landmark", "wildfire", "scatter"],
  },
  {
    id: "settle",
    label: "Établissements & Ouvrages",
    kinds: ["town", "port", "building", "road", "farm", "wall", "ruin"],
  },
];

export const INFLUENCE_FIELD_SCOPE = {
  bias: ["orographic_rain"],
  max_span: ["rock_collapse"],
  evaporation: ["spring", "drain"],
  snowline_m: ["snow", "glacier"],
  prop_kind: ["scatter"],
  height_m: ["dam", "wall", "glacier"],
  depth: ["quarry", "excavate"],
  form: ["forest", "flowers", "mycelium", "landmark", "building", "dune", "scatter"],
  spread: ["forest", "flowers", "mycelium", "landmark", "dune"],
};

export function processCategory(kind) {
  for (const group of PROCESS_GROUPS) {
    if (group.kinds.includes(kind)) return group.id;
  }
  return "geo";
}

export function populateCategorizedSelect(select, entries) {
  if (!select) return;
  const entryMap = new Map(entries);
  const used = new Set();
  const fragment = document.createDocumentFragment();
  for (const group of PROCESS_GROUPS) {
    const options = [];
    for (const kind of group.kinds) {
      if (!entryMap.has(kind) || used.has(kind)) continue;
      used.add(kind);
      options.push(new Option(entryMap.get(kind), kind));
    }
    if (options.length) {
      const optgroup = document.createElement("optgroup");
      optgroup.label = group.label;
      optgroup.append(...options);
      fragment.append(optgroup);
    }
  }
  const leftovers = [];
  for (const [kind, label] of entries) {
    if (!used.has(kind)) leftovers.push(new Option(label, kind));
  }
  if (leftovers.length) {
    const optgroup = document.createElement("optgroup");
    optgroup.label = "Autres";
    optgroup.append(...leftovers);
    fragment.append(optgroup);
  }
  select.replaceChildren(fragment);
}

export function syncInfluenceFieldVisibility(form) {
  if (!form) return;
  const kind = form.elements?.kind?.value || "";
  for (const el of form.querySelectorAll("[data-kind-scope]")) {
    const scope = (el.dataset.kindScope || "").split(/\s+/).filter(Boolean);
    el.hidden = scope.length > 0 && !scope.includes(kind);
  }
}

export function populateInfluenceForm(form, inf = null, fallbackCycle = 0) {
  const e = form.elements;
  e.id.value = inf?.id || "";
  e.kind.value = inf?.kind || "runoff";
  e.caption.value = inf?.caption || "";
  e.start_tick.value = inf ? inf.start_tick : Math.max(0, fallbackCycle);
  e.end_tick.value = inf ? inf.end_tick : Math.max(0, fallbackCycle) + 8;
  e.cadence.value = inf?.cadence ?? 1;
  e.phase_order.value = inf?.phase_order ?? "";
  e.priority.value = inf?.priority ?? 1.0;
  e.x.value = inf?.x ?? 0;
  e.z.value = inf?.z ?? 0;
  e.radius.value = inf?.radius ?? 160;
  e.strength.value = inf?.strength ?? 1.5;
  e.bearing.value = inf?.bearing ?? 0;
  e.bias.value = inf?.bias ?? 0;
  e.max_span.value = inf?.max_span ?? 12;
  if (e.evaporation) e.evaporation.value = inf?.evaporation ?? 0.05;
  if (e.snowline_m) e.snowline_m.value = inf?.snowline_m ?? 80;
  if (e.prop_kind) e.prop_kind.value = inf?.prop_kind || "auto";
  if (e.height_m) e.height_m.value = inf?.height_m ?? "";
  if (e.depth) e.depth.value = inf?.depth ?? "";
  if (e.resolution_m) e.resolution_m.value = inf?.resolution_m ?? "";
  if (e.form) e.form.value = inf?.form || "natural";
  if (e.spread) e.spread.value = inf?.spread ?? 1.0;
  syncInfluenceFieldVisibility(form);

  const fm = inf?.field_mask;
  e.field_name.value = fm?.field || "";
  e.field_min.value = fm?.min ?? "";
  e.field_max.value = fm?.max ?? "";
  e.field_feather.value = fm?.feather ?? "";
  e.field_invert.checked = Boolean(fm?.invert);
  e.field_frozen.checked = Boolean(fm?.frozen);
}

export function readInfluenceForm(form, makeId, existing = null) {
  const e = form.elements;
  const spec = {
    id: e.id.value.trim() || makeId(),
    kind: e.kind.value,
    start_tick: e.start_tick.valueAsNumber,
    end_tick: e.end_tick.valueAsNumber,
    cadence: e.cadence.valueAsNumber || 1,
    priority: Number.isFinite(e.priority.valueAsNumber) ? e.priority.valueAsNumber : 1.0,
    x: Number.isFinite(e.x.valueAsNumber) ? e.x.valueAsNumber : 0,
    z: Number.isFinite(e.z.valueAsNumber) ? e.z.valueAsNumber : 0,
    radius: Number.isFinite(e.radius.valueAsNumber) ? e.radius.valueAsNumber : 120,
    strength: Number.isFinite(e.strength.valueAsNumber) ? e.strength.valueAsNumber : 1.0,
    bearing: Number.isFinite(e.bearing.valueAsNumber) ? e.bearing.valueAsNumber : 0,
  };
  if (existing?.mask) spec.mask = existing.mask;
  if (e.caption.value.trim()) spec.caption = e.caption.value.trim();
  if (e.phase_order.value !== "" && Number.isFinite(e.phase_order.valueAsNumber)) {
    spec.phase_order = Math.trunc(e.phase_order.valueAsNumber);
  }
  if (spec.kind === "orographic_rain" && Number.isFinite(e.bias.valueAsNumber)) {
    spec.bias = e.bias.valueAsNumber;
  }
  if (spec.kind === "rock_collapse" && Number.isFinite(e.max_span.valueAsNumber)) {
    spec.max_span = e.max_span.valueAsNumber;
  }
  if (["spring", "drain"].includes(spec.kind) && e.evaporation && Number.isFinite(e.evaporation.valueAsNumber)) {
    spec.evaporation = e.evaporation.valueAsNumber;
  }
  if (["snow", "glacier"].includes(spec.kind) && e.snowline_m && Number.isFinite(e.snowline_m.valueAsNumber)) {
    spec.snowline_m = e.snowline_m.valueAsNumber;
  }
  if (spec.kind === "scatter" && e.prop_kind?.value && e.prop_kind.value !== "auto") {
    spec.prop_kind = e.prop_kind.value;
  }
  if (e.height_m && e.height_m.value !== "" && Number.isFinite(e.height_m.valueAsNumber)) {
    spec.height_m = e.height_m.valueAsNumber;
  }
  if (e.depth && e.depth.value !== "" && Number.isFinite(e.depth.valueAsNumber)) {
    spec.depth = e.depth.valueAsNumber;
  }
  if (e.resolution_m && e.resolution_m.value !== "" && Number.isFinite(e.resolution_m.valueAsNumber)) {
    spec.resolution_m = e.resolution_m.valueAsNumber;
  }
  if (e.form?.value && e.form.value !== "natural") spec.form = e.form.value;
  if (e.spread && Number.isFinite(e.spread.valueAsNumber) && e.spread.valueAsNumber !== 1) {
    spec.spread = e.spread.valueAsNumber;
  }
  if (e.field_name.value) {
    const fm = {
      field: e.field_name.value,
      invert: e.field_invert.checked,
      frozen: e.field_frozen.checked,
    };
    if (e.field_min.value !== "" && Number.isFinite(e.field_min.valueAsNumber)) fm.min = e.field_min.valueAsNumber;
    if (e.field_max.value !== "" && Number.isFinite(e.field_max.valueAsNumber)) fm.max = e.field_max.valueAsNumber;
    if (e.field_feather.value !== "" && Number.isFinite(e.field_feather.valueAsNumber)) fm.feather = e.field_feather.valueAsNumber;
    spec.field_mask = fm;
  }
  return spec;
}

export function renderDiagnostics(output, reports = []) {
  if (!reports?.length) {
    output.hidden = true;
    output.textContent = "";
    return;
  }
  const active = reports.filter(r => r.status === "active").length;
  const done = reports.filter(r => r.status === "completed").length;
  const stalled = reports.filter(r => r.status === "stalled");
  output.hidden = false;
  if (stalled.length) {
    output.textContent = `${active + done}/${reports.length} actives/terminées · ${stalled.length} bloquée(s) : `
      + stalled.map(r => `${r.id} (${r.reason || "sans effet"})`).join(", ");
  } else {
    output.textContent = `Influences : ${done} terminée(s), ${active} active(s) sur ${reports.length}.`;
  }
}
