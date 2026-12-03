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
