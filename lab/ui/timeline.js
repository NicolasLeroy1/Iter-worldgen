// Concurrent influence timeline lanes and stall/status badges.

export function formatInfluenceStatus(report) {
  if (!report) return { label: "Planifié", cls: "badge-pending", title: "" };
  switch (report.status) {
    case "muted":
      return { label: "Muet", cls: "badge-muted", title: "Influence désactivée" };
    case "stalled": {
      const why = report.reason === "empty_mask"
        ? "Masque dérivé vide"
        : report.reason === "no_op_equilibrium"
          ? "Équilibre atteint (effet nul)"
          : "Inactif";
      return { label: "Bloqué · " + why, cls: "badge-stalled", title: why };
    }
    case "completed":
      return { label: "Terminé", cls: "badge-done", title: `${report.effective_ticks}/${report.executed_ticks} cycles actifs` };
    case "active":
      return { label: "Actif", cls: "badge-active", title: `${report.effective_ticks}/${report.executed_ticks} cycles actifs` };
    default:
      return { label: "En attente", cls: "badge-pending", title: "" };
  }
}

export function renderInfluenceLanes(
  container,
  influences,
  reports = [],
  { selectedId = null, totalCycles = 1, onSelect, onToggleMute, onDelete, onAdjustRange } = {},
) {
  container.replaceChildren();
  const reportById = new Map((reports || []).map(r => [r.id, r]));
  const spanTotal = Math.max(1, totalCycles, ...influences.map(i => i.end_tick || i.start_tick || 1));

  for (const inf of influences) {
    const li = document.createElement("li");
    li.className = "influence-lane" + (inf.id === selectedId ? " is-selected" : "");
    const mute = document.createElement("input");
    mute.type = "checkbox";
    mute.checked = !inf.muted;
    mute.title = inf.muted ? "Réactiver cette influence" : "Désactiver temporairement";
    mute.onchange = () => onToggleMute?.(inf.id);

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "influence-lane-select";
    btn.setAttribute("aria-pressed", String(inf.id === selectedId));
    btn.onclick = () => onSelect?.(inf.id);

    const title = document.createElement("strong");
    title.textContent = inf.caption || inf.id;

    const meta = document.createElement("small");
    const fm = inf.field_mask ? ` · filtre ${inf.field_mask.field}${inf.field_mask.frozen ? " (figé)" : " (dynamique)"}` : "";
    meta.textContent = `${inf.kind} · cycles ${inf.start_tick}–${inf.end_tick} · phase ${inf.phase_order ?? "auto"}${fm}`;

    const badgeInfo = formatInfluenceStatus(reportById.get(inf.id));
    const badge = document.createElement("span");
    badge.className = "influence-badge " + badgeInfo.cls;
    badge.textContent = badgeInfo.label;
    if (badgeInfo.title) badge.title = badgeInfo.title;

    const barWrap = document.createElement("div");
    barWrap.className = "influence-span-track";
    const bar = document.createElement("div");
    bar.className = "influence-span-bar";
    const leftPct = Math.min(100, (inf.start_tick / spanTotal) * 100);
    const widthPct = Math.max(3, Math.min(100 - leftPct, (((inf.end_tick ?? inf.start_tick + 1) - inf.start_tick) / spanTotal) * 100));
    bar.style.left = leftPct.toFixed(1) + "%";
    bar.style.width = widthPct.toFixed(1) + "%";
    barWrap.append(bar);

    btn.append(title, meta, badge, barWrap);

    const nudgeMinus = document.createElement("button");
    nudgeMinus.type = "button";
    nudgeMinus.className = "influence-nudge";
    nudgeMinus.textContent = "−4";
    nudgeMinus.title = "Raccourcir la fenêtre de 4 cycles";
    nudgeMinus.onclick = () => onAdjustRange?.(inf.id, -4);

    const nudgePlus = document.createElement("button");
    nudgePlus.type = "button";
    nudgePlus.className = "influence-nudge";
    nudgePlus.textContent = "+4";
    nudgePlus.title = "Étendre la fenêtre de 4 cycles";
    nudgePlus.onclick = () => onAdjustRange?.(inf.id, 4);

    const remove = document.createElement("button");
    remove.type = "button";
    remove.className = "influence-delete";
    remove.textContent = "×";
    remove.title = "Supprimer cette influence";
    remove.onclick = () => onDelete?.(inf.id);

    li.append(mute, btn, nudgeMinus, nudgePlus, remove);
    container.append(li);
  }
}

const HYDRO_KINDS = new Set(["runoff", "spring", "drain", "dam", "orographic_rain", "rain", "snow", "glacier", "storm_surge", "coastal_drift", "beach", "wind"]);
const ECO_KINDS = new Set(["forest", "succession", "meadow", "flowers", "mycelium", "landmark", "wildfire", "scatter"]);
const SETTLE_KINDS = new Set(["town", "port", "building", "road", "farm", "wall", "ruin"]);

function kindClass(kind) {
  if (HYDRO_KINDS.has(kind)) return "cat-hydro";
  if (ECO_KINDS.has(kind)) return "cat-eco";
  if (SETTLE_KINDS.has(kind)) return "cat-settle";
  return "cat-geo";
}

export function renderSequencer(
  container,
  {
    sequence = [],
    influences = [],
    reports = [],
    totalCycles = 1,
    currentCycle = 0,
    selectedEventId = null,
    selectedInfluenceId = null,
    onSelectEvent,
    onSelectInfluence,
    onScrub,
  } = {},
) {
  if (!container) return;
  container.replaceChildren();

  const maxEnd = Math.max(
    1,
    totalCycles,
    ...sequence.map(item => Math.max(item.at + 1, item.end || item.at + 1)),
    ...influences.map(inf => Math.max((inf.end_tick ?? inf.start_tick + 1), inf.start_tick + 1)),
  );
  const clampedCycle = Math.max(0, Math.min(maxEnd, currentCycle));
  const headPct = (clampedCycle / maxEnd) * 100;

  const ruler = document.createElement("div");
  ruler.className = "seq-ruler";
  const rulerCorner = document.createElement("div");
  rulerCorner.className = "seq-corner";
  rulerCorner.textContent = "Pistes";
  const rulerTrack = document.createElement("div");
  rulerTrack.className = "seq-ruler-track";
  rulerTrack.title = "Cliquer ou glisser pour placer la tête de lecture";

  const step = maxEnd <= 16 ? 2 : maxEnd <= 40 ? 5 : maxEnd <= 96 ? 10 : 20;
  for (let t = 0; t <= maxEnd; t += step) {
    const tick = document.createElement("span");
    tick.className = "seq-tick";
    tick.style.left = ((t / maxEnd) * 100).toFixed(2) + "%";
    tick.textContent = String(t);
    rulerTrack.append(tick);
  }
  const rulerHead = document.createElement("div");
  rulerHead.className = "seq-playhead-cap";
  rulerHead.style.left = headPct.toFixed(2) + "%";
  rulerTrack.append(rulerHead);

  if (onScrub) {
    const scrubAt = clientX => {
      const rect = rulerTrack.getBoundingClientRect();
      if (!rect.width) return;
      const ratio = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
      onScrub(Math.round(ratio * maxEnd));
    };
    rulerTrack.addEventListener("pointerdown", e => {
      if (e.button !== 0) return;
      rulerTrack.setPointerCapture(e.pointerId);
      scrubAt(e.clientX);
      const onMove = ev => scrubAt(ev.clientX);
      const onUp = () => {
        rulerTrack.removeEventListener("pointermove", onMove);
        rulerTrack.removeEventListener("pointerup", onUp);
        rulerTrack.removeEventListener("pointercancel", onUp);
      };
      rulerTrack.addEventListener("pointermove", onMove);
      rulerTrack.addEventListener("pointerup", onUp);
      rulerTrack.addEventListener("pointercancel", onUp);
    });
  }

  ruler.append(rulerCorner, rulerTrack);
  container.append(ruler);

  const tracks = document.createElement("div");
  tracks.className = "seq-tracks";

  const reportById = new Map((reports || []).map(r => [r.id, r]));

  if (!sequence.length && !influences.length) {
    const empty = document.createElement("div");
    empty.className = "seq-empty";
    empty.textContent = "Aucune piste temporelle. Ajoutez une opération, un geste ou une influence markovienne.";
    tracks.append(empty);
  } else {
    for (const row of sequence) {
      const { entry, at, end } = row;
      const item = document.createElement("div");
      item.className = "seq-row" + (entry.id === selectedEventId ? " is-selected" : "") + (entry.muted ? " is-muted" : "");

      const label = document.createElement("button");
      label.type = "button";
      label.className = "seq-label";
      label.textContent = entry.caption || entry.kind;
      label.title = `${entry.kind} (${at} → ${Math.max(at, end)})`;
      label.onclick = () => onSelectEvent?.(entry.id);

      const lane = document.createElement("div");
      lane.className = "seq-lane";
      const bar = document.createElement("button");
      bar.type = "button";
      const span = Math.max(1, end - at);
      bar.className = "seq-bar " + kindClass(entry.kind);
      bar.style.left = ((at / maxEnd) * 100).toFixed(2) + "%";
      bar.style.width = Math.max(1.5, (span / maxEnd) * 100).toFixed(2) + "%";
      bar.textContent = span > 1 ? `${entry.kind} · ${at}–${at + span}` : entry.kind;
      bar.title = `${entry.caption || entry.kind} (${at} → ${at + span})`;
      bar.onclick = () => onSelectEvent?.(entry.id);
      lane.append(bar);

      item.append(label, lane);
      tracks.append(item);
    }

    for (const inf of influences) {
      const start = inf.start_tick ?? 0;
      const end = Math.max(start + 1, inf.end_tick ?? start + 1);
      const status = formatInfluenceStatus(reportById.get(inf.id));
      const item = document.createElement("div");
      item.className = "seq-row seq-row-inf" + (inf.id === selectedInfluenceId ? " is-selected" : "") + (inf.muted ? " is-muted" : "");

      const label = document.createElement("button");
      label.type = "button";
      label.className = "seq-label";
      label.textContent = "⚡ " + (inf.caption || inf.id);
      label.title = `${inf.kind} (${start}–${end}) · ${status.label}`;
      label.onclick = () => onSelectInfluence?.(inf.id);

      const lane = document.createElement("div");
      lane.className = "seq-lane";
      const bar = document.createElement("button");
      bar.type = "button";
      bar.className = "seq-bar seq-bar-inf " + status.cls;
      bar.style.left = ((start / maxEnd) * 100).toFixed(2) + "%";
      bar.style.width = Math.max(1.5, ((end - start) / maxEnd) * 100).toFixed(2) + "%";
      bar.textContent = `${inf.kind} · ${start}–${end}`;
      bar.title = `${inf.caption || inf.kind} · ${status.label}`;
      bar.onclick = () => onSelectInfluence?.(inf.id);
      lane.append(bar);

      item.append(label, lane);
      tracks.append(item);
    }
  }

  const needle = document.createElement("div");
  needle.className = "seq-playhead";
  needle.style.left = `calc(132px + (100% - 132px) * ${(clampedCycle / maxEnd).toFixed(4)})`;
  tracks.append(needle);

  container.append(tracks);
}
