// Project masks live on the regional survey grid. Central differences in metres
// give consistent slope angles at different pitches; edges use one-sided samples.
export function slopeAtCell({width, height, pitch, elevation}, i) {
  const x = i % width, z = Math.floor(i / width);
  const west = Math.max(0, x - 1), east = Math.min(width - 1, x + 1);
  const north = Math.max(0, z - 1), south = Math.min(height - 1, z + 1);
  const dx = (elevation[z * width + east] - elevation[z * width + west]) / ((east - west || 1) * pitch);
  const dz = (elevation[south * width + x] - elevation[north * width + x]) / ((south - north || 1) * pitch);
  return Math.atan(Math.hypot(dx, dz)) * 180 / Math.PI;
}

export function slopeAngles(survey) {
  const slopes = new Float32Array(survey.elevation.length);
  for (let i = 0; i < slopes.length; i++) slopes[i] = slopeAtCell(survey, i);
  return slopes;
}

function membership(value, min, max, feather) {
  const distance = Math.max(min - value, value - max, 0);
  if (!distance) return 1;
  if (distance >= feather) return 0;
  const t = 1 - distance / feather;
  return t * t * (3 - 2 * t);
}

// The selection is frozen from one frame. A protection byte has binary semantics
// in the engine, whereas influence is a continuous 0–255 simulation multiplier.
export function terrainMask(elevation, slopes, {heightMin, heightMax, heightFeather,
    slopeMin, slopeMax, slopeFeather, invert, combine}, kind, existing) {
  const values = new Uint8Array(elevation.length);
  const protect = kind === "protection";
  let changed = 0, sum = 0;
  for (let i = 0; i < values.length; i++) {
    let fraction = membership(elevation[i], heightMin, heightMax, protect ? 0 : heightFeather);
    if (slopes) fraction *= membership(slopes[i], slopeMin, slopeMax, protect ? 0 : slopeFeather);
    const pick = Math.round(255 * (invert ? 1 - fraction : fraction));
    const previous = existing ? existing[i] : (protect ? 0 : 255);
    const base = protect && previous ? 255 : previous;
    let result = pick;
    if (combine === "union") result = Math.max(base, pick);
    else if (combine === "exclude") result = Math.min(base, 255 - pick);
    else if (combine === "intersect") result = Math.min(base, pick);
    values[i] = result === base ? previous : result;
    sum += result;
    if (result !== base) changed++;
  }
  return {values, changed, equivalentCells: sum / 255};
}

export function featureMaskForm(form, {read, apply, requestSurvey, repaint}) {
  const fields = form.elements;
  const status = form.querySelector("output");
  const feathers = form.querySelector("[data-feathers]");
  const areaFormat = new Intl.NumberFormat("fr", {maximumSignificantDigits: 3});
  let state, preview, slopes, existing;

  function update() {
    preview = undefined;
    fields.apply.disabled = true;
    if (!state?.enabled) return;
    const {survey, cycle, kind, busy} = state;
    const protect = kind === "protection";
    feathers.hidden = feathers.disabled = protect;
    fields.sample.hidden = !!survey;
    fields.sample.disabled = busy;
    fields.sample.textContent = "Calculer le cycle " + cycle + " à pleine résolution";
    if (!survey) {
      status.textContent = busy ? "Calcul du terrain en cours…" : "Ce masque se mesure sur le cycle sélectionné à la maille du projet.";
      repaint();
      return;
    }
    const value = (name, fallback) => fields[name].value === "" ? fallback : fields[name].valueAsNumber;
    const limits = {
      heightMin: value("heightMin", -Infinity), heightMax: value("heightMax", Infinity),
      slopeMin: value("slopeMin", -Infinity), slopeMax: value("slopeMax", Infinity),
      heightFeather: value("heightFeather", 0), slopeFeather: value("slopeFeather", 0),
      invert: fields.invert.checked, combine: fields.combine.value
    };
    const usesSlope = Number.isFinite(limits.slopeMin) || Number.isFinite(limits.slopeMax);
    const usesHeight = Number.isFinite(limits.heightMin) || Number.isFinite(limits.heightMax);
    if (!form.checkValidity() || limits.heightMin > limits.heightMax || limits.slopeMin > limits.slopeMax) {
      status.textContent = "Vérifiez les intervalles et les largeurs de transition.";
    } else if (!usesHeight && !usesSlope) {
      status.textContent = "Indiquez au moins une limite d’altitude ou de pente.";
    } else {
      if (usesSlope && !slopes) slopes = slopeAngles(survey);
      preview = terrainMask(survey.elevation, usesSlope ? slopes : null, limits, kind, existing);
      const area = preview.equivalentCells * survey.pitch ** 2;
      const formatted = area >= 10000 ? areaFormat.format(area / 10000) + " ha" : areaFormat.format(area) + " m²";
      const effect = protect ? "surface protégée " : "surface pondérée par l’influence ";
      status.textContent = "Cycle " + cycle + " · maille " + areaFormat.format(survey.pitch) + " m · " +
        effect + formatted + (preview.changed ? "" : " · masque identique");
      fields.apply.disabled = !preview.changed;
    }
    repaint();
  }

  fields.sample.onclick = requestSurvey;
  form.oninput = update;
  form.onsubmit = event => {
    event.preventDefault();
    // Refresh the source synchronously in the host before committing a result.
    if (preview?.changed) apply(preview.values, state);
  };
  return {
    sync(next) {
      const changed = !state || Object.keys(next).some(key => next[key] !== state[key]);
      if (!changed) return;
      if (next.survey !== state?.survey) slopes = undefined;
      if (next.original !== state?.original || next.enabled !== state?.enabled)
        existing = next.enabled && next.original ? read(next.original) : undefined;
      state = next;
      form.hidden = !next.enabled;
      update();
    },
    values() { return preview?.values; }
  };
}
