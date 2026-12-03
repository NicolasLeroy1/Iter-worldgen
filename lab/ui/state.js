// Pure state, non-linear history branching, concurrent influence reducers, and throttled safe saving.

export const MAX_HISTORY_ENTRIES = 100;

export function createHistory(initialSnapshot, initialBranch = "main") {
  const clone = structuredClone(initialSnapshot);
  return {
    activeBranch: initialBranch,
    branches: {
      [initialBranch]: {
        name: initialBranch,
        entries: [],
        redo: [],
        current: clone,
      },
    },
  };
}

export function listBranches(history) {
  return Object.keys(history.branches);
}

export function currentBranch(history) {
  return history.branches[history.activeBranch];
}

export function commitState(history, snapshot, label = "") {
  const active = currentBranch(history);
  const nextCurrent = structuredClone(snapshot);
  const entries = [...active.entries, { snapshot: structuredClone(active.current), label }];
  if (entries.length > MAX_HISTORY_ENTRIES) {
    entries.splice(0, entries.length - MAX_HISTORY_ENTRIES);
  }
  return {
    ...history,
    branches: {
      ...history.branches,
      [history.activeBranch]: {
        ...active,
        entries,
        redo: [],
        current: nextCurrent,
      },
    },
  };
}

export function undoState(history) {
  const active = currentBranch(history);
  if (!active.entries.length) return { history, restored: null };
  const entries = active.entries.slice(0, -1);
  const previous = active.entries[active.entries.length - 1];
  const redo = [{ snapshot: structuredClone(active.current), label: previous.label }, ...active.redo];
  const restored = structuredClone(previous.snapshot);
  return {
    restored,
    history: {
      ...history,
      branches: {
        ...history.branches,
        [history.activeBranch]: {
          ...active,
          entries,
          redo,
          current: structuredClone(restored),
        },
      },
    },
  };
}

export function redoState(history) {
  const active = currentBranch(history);
  if (!active.redo.length) return { history, restored: null };
  const [nextItem, ...redo] = active.redo;
  const entries = [...active.entries, { snapshot: structuredClone(active.current), label: nextItem.label }];
  const restored = structuredClone(nextItem.snapshot);
  return {
    restored,
    history: {
      ...history,
      branches: {
        ...history.branches,
        [history.activeBranch]: {
          ...active,
          entries,
          redo,
          current: structuredClone(restored),
        },
      },
    },
  };
}

export function createBranch(history, name) {
  const clean = String(name || "").trim();
  if (!clean) throw new Error("Branch name must be non-empty");
  if (Object.hasOwn(history.branches, clean)) {
    throw new Error(`Branch '${clean}' already exists`);
  }
  const active = currentBranch(history);
  return {
    activeBranch: clean,
    branches: {
      ...history.branches,
      [clean]: {
        name: clean,
        entries: structuredClone(active.entries),
        redo: [],
        current: structuredClone(active.current),
      },
    },
  };
}

export function switchBranch(history, name) {
  if (!Object.hasOwn(history.branches, name)) {
    throw new Error(`Unknown history branch '${name}'`);
  }
  const branch = history.branches[name];
  return {
    restored: structuredClone(branch.current),
    history: {
      ...history,
      activeBranch: name,
    },
  };
}

export function normalizeInfluence(spec) {
  if (!spec || typeof spec !== "object") {
    throw new Error("Expected influence object");
  }
  const id = String(spec.id || "").trim();
  if (!id || id.length > 80) throw new Error("Influence ID must be 1–80 characters");
  const kind = String(spec.kind || "").trim();
  if (!kind) throw new Error("Influence kind is required");
  const start = Number.isInteger(spec.start_tick) ? spec.start_tick : 0;
  const end = Number.isInteger(spec.end_tick)
    ? spec.end_tick
    : start + (Number.isInteger(spec.cycles) ? spec.cycles : Number.isInteger(spec.duration) ? spec.duration : 1);
  if (start < 0 || start > 512 || end < start || end > 512) {
    throw new Error("Influence ticks must stay within 0..512");
  }
  const cadence = Number.isInteger(spec.cadence) && spec.cadence >= 1 ? Math.min(512, spec.cadence) : 1;
  const priority = typeof spec.priority === "number" && Number.isFinite(spec.priority)
    ? Math.max(0, Math.min(1, spec.priority))
    : 1.0;
  const normalized = {
    ...structuredClone(spec),
    id,
    kind,
    start_tick: start,
    end_tick: end,
    cadence,
    priority,
    muted: Boolean(spec.muted),
  };
  if (spec.field_mask === null || spec.field_mask === undefined) {
    delete normalized.field_mask;
  }
  return normalized;
}

export function upsertInfluence(project, spec) {
  const item = normalizeInfluence(spec);
  const existing = Array.isArray(project.influences) ? project.influences : [];
  const index = existing.findIndex(entry => entry.id === item.id);
  const influences = index >= 0
    ? existing.map((entry, idx) => (idx === index ? item : entry))
    : [...existing, item];
  if (influences.length > 128) throw new Error("Maximum 128 concurrent influences supported");
  return { ...project, influences };
}

export function removeInfluence(project, id) {
  const existing = Array.isArray(project.influences) ? project.influences : [];
  return {
    ...project,
    influences: existing.filter(entry => entry.id !== id),
  };
}

export function toggleInfluenceMute(project, id, muted = undefined) {
  const existing = Array.isArray(project.influences) ? project.influences : [];
  return {
    ...project,
    influences: existing.map(entry =>
      entry.id === id ? { ...entry, muted: muted === undefined ? !entry.muted : Boolean(muted) } : entry
    ),
  };
}

export function createThrottledSaver(saveFn, delayMs = 450, onError = () => {}) {
  let timer = null;
  let pendingArgs = null;
  let inFlight = Promise.resolve();

  function runNow(args) {
    inFlight = inFlight
      .catch(() => {})
      .then(() => saveFn(...args))
      .catch(err => onError(err));
    return inFlight;
  }

  return {
    schedule(...args) {
      pendingArgs = args;
      if (timer !== null) return;
      timer = setTimeout(() => {
        timer = null;
        const latest = pendingArgs;
        pendingArgs = null;
        if (latest) runNow(latest);
      }, delayMs);
    },
    flush(...overrideArgs) {
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      const args = overrideArgs.length ? overrideArgs : pendingArgs;
      pendingArgs = null;
      return args ? runNow(args) : inFlight;
    },
    cancel() {
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      pendingArgs = null;
    },
  };
}

function smoothstep(edge0, edge1, x) {
  if (edge1 <= edge0) return x >= edge0 ? 1 : 0;
  const t = Math.max(0, Math.min(1, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

export function evaluateDerivedField(survey, fieldName) {
  if (!survey?.elevation || !survey.width || !survey.height) return null;
  const { width: w, height: h, pitch, elevation } = survey;
  const n = widthHeight(w, h);
  const out = new Float32Array(n);
  if (fieldName === "elevation") {
    out.set(elevation);
    return out;
  }
  if (fieldName === "slope" || fieldName === "insolation") {
    const invNormSun = 1 / Math.hypot(-0.35, 0.72, 0.597);
    const sx = -0.35 * invNormSun, sy = 0.72 * invNormSun, sz = 0.597 * invNormSun;
    for (let z = 0; z < h; z++) {
      for (let x = 0; x < w; x++) {
        const i = z * w + x;
        const c = elevation[i];
        const hl = x > 0 ? elevation[i - 1] : c, hr = x + 1 < w ? elevation[i + 1] : c;
        const hu = z > 0 ? elevation[i - w] : c, hd = z + 1 < h ? elevation[i + w] : c;
        const dx = (hr - hl) / (((x > 0 ? 1 : 0) + (x + 1 < w ? 1 : 0) || 1) * pitch);
        const dz = (hd - hu) / (((z > 0 ? 1 : 0) + (z + 1 < h ? 1 : 0) || 1) * pitch);
        if (fieldName === "slope") {
          out[i] = Math.atan(Math.hypot(dx, dz)) * (180 / Math.PI);
        } else {
          const len = Math.hypot(dx, 1, dz) || 1;
          out[i] = Math.max(0, Math.min(1, (-dx * sx + sy - dz * sz) / len));
        }
      }
    }
    return out;
  }
  if (fieldName === "water_depth") {
    const water = survey.water || [];
    for (let i = 0; i < n; i++) out[i] = water[i] ?? 0;
    return out;
  }
  if (fieldName === "moisture") {
    const rain = survey.rain || [], water = survey.water || [];
    for (let i = 0; i < n; i++) out[i] = Math.max(0, (rain[i] ?? 0) + 0.35 * Math.min(2, water[i] ?? 0));
    return out;
  }
  if (fieldName === "snow_depth") {
    const snow = survey.snow || [];
    for (let i = 0; i < n; i++) out[i] = snow[i] ?? 0;
    return out;
  }
  if (fieldName === "wetness") {
    const wt = survey.water_table || [], water = survey.water || [], rain = survey.rain || [];
    for (let i = 0; i < n; i++) {
      out[i] = Math.max(0, Math.min(1, (wt[i] ?? 0) + 0.45 * Math.min(2, water[i] ?? 0) + 0.35 * (rain[i] ?? 0)));
    }
    return out;
  }
  if (fieldName === "soil_thickness") {
    const sand = survey.beach_sand || [], ash = survey.mobile_ash || [];
    for (let i = 0; i < n; i++) out[i] = (sand[i] ?? 0) + (ash[i] ?? 0);
    return out;
  }
  if (fieldName === "lava_thickness") {
    const cover = survey.cover || [];
    for (let i = 0; i < n; i++) out[i] = cover[4 * i + 1] === 6 ? 1 : 0;
    return out;
  }
  if (fieldName === "habitat") {
    const sl = survey.recipe?.sea_level ?? 0;
    const hasSea = survey.recipe?.sea_level !== null;
    const rain = survey.rain || [], water = survey.water || [];
    for (let i = 0; i < n; i++) {
      const g = elevation[i], wv = water[i] ?? 0;
      if ((hasSea && g <= sl) || wv >= 1.5) { out[i] = 0; continue; }
      const moist = Math.max(0.1, Math.min(1, 0.25 + 0.55 * (rain[i] ?? 0.6) + 0.2 * wv));
      out[i] = moist * (1 - smoothstep(0.3, 1.5, wv));
    }
    return out;
  }
  return out;
}

function widthHeight(w, h) {
  return w * h;
}

export function evaluateFieldMask(values, mask) {
  if (!values || !mask) return null;
  const out = new Uint8Array(values.length);
  const feather = Math.max(0, Number.isFinite(mask.feather) ? mask.feather : 0);
  const hasMin = mask.min !== undefined && mask.min !== null && Number.isFinite(mask.min);
  const hasMax = mask.max !== undefined && mask.max !== null && Number.isFinite(mask.max);
  for (let i = 0; i < values.length; i++) {
    const v = values[i];
    const lo = hasMin ? (feather > 0 ? smoothstep(mask.min - feather, mask.min + feather, v) : (v >= mask.min ? 1 : 0)) : 1;
    const hi = hasMax ? (feather > 0 ? 1 - smoothstep(mask.max - feather, mask.max + feather, v) : (v <= mask.max ? 1 : 0)) : 1;
    let w = Math.max(0, Math.min(1, lo * hi));
    if (mask.invert) w = 1 - w;
    out[i] = Math.round(w * 255);
  }
  return out;
}
