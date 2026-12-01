export const operations = {
  flood: ["Crue", "Une source alimente la nappe. L’eau se répartit entre les cellules suivant la hauteur de sa surface libre."],
  karst: ["Dissolution karstique", "L’eau dissout une galerie suivant le lit de roche. Une voûte assez mince finit par s’ouvrir."],
  fault: ["Rupture tectonique", "Le front avance suivant l’azimut. La lèvre droite monte, la gauche s’affaisse et les deux conservent leurs dépôts."],
  convergence: ["Convergence de plaques", "L’azimut oriente la limite entre plaques. En regardant dans ce sens, une chaîne se soulève à droite et une fosse se creuse à gauche."],
  rift: ["Rift continental", "Les deux flancs se soulèvent tandis que le fossé central s’affaisse. L’azimut fixe l’axe du rift."],
  transform: ["Faille transformante", "Les deux flancs coulissent parallèlement à la faille. Le flanc droit avance suivant l’azimut. Le décalage devient visible par pas d’une maille."],
  roots: ["Racines géantes", "Depuis le point planté, de grosses racines se ramifient dans le sous-sol et soulèvent la terre au-dessus de leur trajet. La couche Racines mesure leur épaisseur équivalente."],
  mycelium: ["Mycélium géant", "Un réseau de filaments progresse depuis le foyer, s’épaissit et soulève le sol. La couche Mycélium mesure son épaisseur équivalente."],
  ward: ["Rempart de houle", "La houle arrache le fond au large. Devant l’enceinte, elle ralentit et dépose une levée en croissant."],
  vent: ["Bouche éruptive", "La bouche migre le long d’une fissure. Les coulées suivent les pentes et se figent. À la pulsation suivante, leurs levées dévient la lave."],
  talus: ["Éboulis", "Les grains quittent les pentes qui dépassent leur angle de repos. La cohésion du substrat freine leur départ."],
  runoff: ["Ruissellement", "L’eau rejoint le voisin le plus bas. Le débit accumulé arrache des grains, qui avancent d’une maille par cycle."],
  wind: ["Déflation éolienne", "Le vent prélève les grains exposés et les pousse vers l’aval. Les obstacles ralentissent leur transport."],
  resonance: ["Onde de résonance", "Un anneau part du centre et avance à chaque cycle. La matière arrachée se rassemble sur son bord extérieur."]
};
const el = id => document.getElementById(id);
const label = kind => operations[kind][0];
const number = n => Math.round(n).toLocaleString("fr-FR");
const localOnly = kind => !["talus", "runoff", "wind"].includes(kind);
const directed = kind => !["flood", "resonance", "talus", "runoff"].includes(kind);

function budgetSummary(budget) {
  if (budget.kind === "transform") return number(budget.shifted_column_steps ?? 0) + " déplacements d’une colonne d’une maille";
  if (["rift", "convergence", "fault"].includes(budget.kind)) {
    return number(budget.uplift_m3) + " m³ soulevés · " + number(budget.subsidence_m3) + " m³ affaissés";
  }
  const [field, unit] = {
    flood: ["water_added_m3", "d’eau reçus"], karst: ["dissolved_m3", "dissous"],
    roots: ["growth_m3", "de racines"], mycelium: ["growth_m3", "de mycélium"], vent: ["added_m3", "apportés"]
  }[budget.kind] || ["moved_m3", "déplacés"];
  return number(budget[field] ?? 0) + " m³ " + unit;
}

export function sculptEditor({commit, preview, probe, redraw, status, download}) {
  let passes = [], budgets = [], selected = 0, placing = false, drafting = false;
  let undo = [], redo = [];
  for (const [kind, [name]] of Object.entries(operations)) el("op-kind").add(new Option(name,kind));

  function placeMode(value) {
    placing = value;
    el("op-place").setAttribute("aria-pressed", String(value));
    el("op-place").textContent = value ? "Cliquez sur le terrain…" : "⌖ Placer sur la carte";
  }
  function scope() {
    const kind = el("op-kind").value;
    if (localOnly(kind)) el("op-scope").value = "local";
    el("op-scope").disabled = localOnly(kind);
    const local = el("op-scope").value === "local";
    el("local-scope").hidden = el("radius-label").hidden = !local;
    for (const id of ["op-x", "op-z", "op-radius"]) el(id).disabled = !local;
    el("heading-label").hidden = !directed(kind);
    el("op-heading").disabled = !directed(kind);
    el("op-help").textContent = operations[kind][1];
    if (!local) placeMode(false);
    redraw();
  }
  function form(op) {
    el("op-kind").value = op.kind;
    el("op-caption").value = op.caption || "";
    el("op-cycles").value = op.cycles;
    el("op-power").value = op.strength;
    el("op-scope").value = op.radius ? "local" : "all";
    el("op-radius").value = op.radius || 240;
    el("op-x").value = op.x;
    el("op-z").value = op.z;
    el("op-heading").value = op.bearing;
    scope();
  }
  function list() {
    el("pass-list").replaceChildren();
    passes.forEach((op,i) => {
      const row = document.createElement("li"), button = document.createElement("button");
      const length = document.createElement("small");
      button.type = "button";
      button.textContent = op.caption || label(op.kind);
      button.title = [op.chapter, label(op.kind)].filter(Boolean).join(" · ");
      if (op.chapter && op.chapter !== passes[i-1]?.chapter) {
        const heading = document.createElement("strong");
        heading.className = "chapter-name";
        heading.textContent = op.chapter;
        row.append(heading);
      }
      length.textContent = op.cycles + (op.cycles === 1 ? " cycle" : " cycles");
      button.setAttribute("aria-pressed",String(i === selected && !drafting));
      button.onclick = () => select(i);
      button.append(length);
      row.append(button);
      el("pass-list").append(row);
    });
    el("earlier").disabled = drafting || selected <= 0;
    el("later").disabled = drafting || selected >= passes.length-1;
    el("delete-pass").disabled = drafting || !passes.length;
    el("until-pass").disabled = drafting;
    el("undo-pass").disabled = !undo.length;
    el("redo-pass").disabled = !redo.length;
    el("append-pass").disabled = passes.length >= 20;
    el("clear-passes").disabled = !passes.length;
    el("apply-pass").textContent = drafting ? "Insérer l’opération" : "Appliquer les réglages";
  }
  function select(index) {
    placeMode(false);
    drafting = index < 0 || !passes.length;
    selected = drafting ? -1 : Math.min(index,passes.length-1);
    const [x,z] = probe().map(Math.round);
    form(drafting ? {kind:"vent",cycles:12,strength:4,x,z,radius:240,bearing:45} : passes[selected]);
    list();
  }
  async function edit(next,index) {
    if (next.length>20 || next.reduce((n,op)=>n+Number(op?.cycles),0)>128) {
      status("Une recette accepte 20 opérations et 128 cycles au total.");
      return;
    }
    const previous = passes;
    if (await commit(next)) {
      undo.push(previous);
      if (undo.length>24) undo.shift();
      redo = [];
      select(index);
    }
  }
  async function travel(from,to) {
    const previous = passes, next = from.at(-1);
    if (next && await commit(next)) {
      from.pop();
      to.push(previous);
      select(0);
    }
  }
  function move(direction) {
    const next = [...passes], j = selected+direction;
    [next[selected],next[j]] = [next[j],next[selected]];
    edit(next,j);
  }
  el("append-pass").onclick = () => select(-1);
  el("earlier").onclick = () => move(-1);
  el("later").onclick = () => move(1);
  el("until-pass").onclick = () => preview(passes.slice(0,selected+1).reduce((sum,op)=>sum+op.cycles,0));
  el("delete-pass").onclick = () => edit(passes.filter((_,i)=>i!==selected),Math.max(0,selected-1));
  el("undo-pass").onclick = () => travel(undo,redo);
  el("redo-pass").onclick = () => travel(redo,undo);
  el("clear-passes").onclick = () => edit([], -1);
  el("export-passes").onclick = () => {
    const preset = {format:"terrain-passes", revision:1, passes};
    download(new Blob([JSON.stringify(preset, null, 2)+"\n"], {type:"application/json"}), "terrain-passes.json");
  };
  el("import-passes").onclick = () => el("pass-file").click();
  el("pass-file").onchange = async e => {
    const file = e.target.files[0];
    if (!file) return;
    try {
      if (file.size > 32768) throw Error("Fichier de suite trop volumineux.");
      const preset = JSON.parse(await file.text());
      if (preset?.format !== "terrain-passes" || preset.revision !== 1 || !Array.isArray(preset.passes)) {
        throw Error("Une suite d’opérations au format terrain-passes est attendue.");
      }
      await edit(preset.passes, 0);
    } catch (error) {
      status(error.message);
    } finally {
      e.target.value = "";
    }
  };
  el("op-kind").onchange = el("op-scope").onchange = scope;
  el("op-place").onclick = () => placeMode(!placing);
  el("pass-form").oninput = redraw;
  el("pass-form").onsubmit = e => {
    e.preventDefault();
    const local = el("op-scope").value === "local";
    const op = {kind:el("op-kind").value,cycles:el("op-cycles").valueAsNumber,strength:el("op-power").valueAsNumber,
      x:local ? el("op-x").valueAsNumber : 0, z:local ? el("op-z").valueAsNumber : 0,
      bearing:directed(el("op-kind").value) ? el("op-heading").valueAsNumber : 0,
      radius:local ? el("op-radius").valueAsNumber : 0};
    if (!drafting && passes[selected]?.chapter) op.chapter = passes[selected].chapter;
    if (el("op-caption").value.trim()) op.caption = el("op-caption").value.trim();
    const next = [...passes], index = drafting ? passes.length : selected;
    next[index] = op;
    edit(next,index);
  };
  function clock(tick) {
    el("tick-count").textContent = tick+" / "+el("timeline").max;
  }
  el("timeline").oninput = () => clock(el("timeline").value);
  el("timeline").onchange = () => preview(Number(el("timeline").value));
  return {
    append(steps) { return edit([...passes,...steps],passes.length); },
    sync(recipe, measured, tick, reset, allowed) {
      for (const option of el("op-kind").options) option.hidden = option.disabled = Boolean(allowed && !allowed.includes(option.value));
      if (reset) {undo = []; redo = []; selected = 0;}
      passes = recipe.passes || [];
      budgets = measured.budgets;
      select(Math.max(0,selected));
      const total = passes.reduce((n,op)=>n+op.cycles,0);
      el("timeline").max = total;
      el("timeline").value = tick < 0 ? total : Math.min(tick,total);
      clock(el("timeline").value);
      const b = budgets.at(-1);
      const stage = passes[budgets.length - 1]?.caption || (b && label(b.kind));
      el("budget").textContent = b ? stage+" · "+budgetSummary(b) : "Substrat initial";
      el("budget").title = b ? b.cells+" cellules actives"+(b.balance_m3 != null ? " · Écart du bilan "+(b.water_balance_m3 ?? b.balance_m3).toFixed(2)+" m³" : "") : "";
    },
    marker() {
      if(el("sculpt-page").hidden || el("op-scope").value!=="local")return null;
      const r=el("op-radius").valueAsNumber,x=el("op-x").valueAsNumber,z=el("op-z").valueAsNumber;
      return [r,x,z].every(Number.isFinite) && r>0 ? {kind:"sculpt",radius:r,x,z,
        bearing:Number(el("op-heading").value)||0,directed:directed(el("op-kind").value)} : null;
    },
    place(p) {
      if (!placing || el("sculpt-page").hidden) return false;
      const [x,z] = p.map(Math.round);
      if (Math.max(Math.abs(x),Math.abs(z))>Number(el("op-x").max)) {status("Centre hors du domaine de la recette."); return true;}
      el("op-x").value=x; el("op-z").value=z;
      placeMode(false);redraw();return true;
    }
  };
}
