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
