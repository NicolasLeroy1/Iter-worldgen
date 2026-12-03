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
];

export const COUPLED_INFLUENCE_KINDS = {
  orographic_rain: "Pluie orographique (ombre pluviométrique)",
  coastal_drift: "Dérive littorale (érosion & dépôt)",
  rock_collapse: "Effondrement de voûte karstique",
};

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

  const fm = inf?.field_mask;
  e.field_name.value = fm?.field || "";
  e.field_min.value = fm?.min ?? "";
  e.field_max.value = fm?.max ?? "";
  e.field_feather.value = fm?.feather ?? "";
  e.field_invert.checked = Boolean(fm?.invert);
  e.field_frozen.checked = Boolean(fm?.frozen);
}

export function readInfluenceForm(form, makeId) {
  const e = form.elements;
  const spec = {
    id: e.id.value.trim() || makeId(),
    kind: e.kind.value,
    start_tick: e.start_tick.valueAsNumber,
    end_tick: e.end_tick.valueAsNumber,
    cadence: e.cadence.valueAsNumber || 1,
    priority: Number.isFinite(e.priority.valueAsNumber) ? e.priority.valueAsNumber : 1.0,
    x: e.x.valueAsNumber || 0,
    z: e.z.valueAsNumber || 0,
    radius: e.radius.valueAsNumber || 120,
    strength: e.strength.valueAsNumber || 1.0,
    bearing: e.bearing.valueAsNumber || 0,
  };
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
