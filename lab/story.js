const el = id => document.getElementById(id);
async function request(path, body, signal) {
  const res = await fetch("/api/v1/" + path, {method:"POST", headers:{"Content-Type":"application/json"}, body:JSON.stringify(body), signal});
  if (!res.ok) throw Error(await res.text());
  return res;
}

export function studio({current, open, append, status, download, registerModels}) {
  let motifs = [], selected, render, url, lastBlob;
  function select() {
    const motif = motifs.find(m=>m.id===selected);
    for (const button of el("story-motifs").children) button.setAttribute("aria-pressed", String(button.dataset.motif===selected));
    el("story-event").textContent = motif.event;
    el("story-trace").textContent = motif.trace;
  }
  async function composition() {
    const body = {motif:selected, variation:current().recipe?.variation ?? 824719};
    for (const key of ["x","z","radius","bearing","intensity"]) body[key] = el("story-"+key).valueAsNumber;
    return (await request("compose",body)).json();
  }

  el("story-form").onsubmit = async e => {
    e.preventDefault();
    try {
      const recipe = await composition();
      if (e.submitter?.id==="append-story") await append(recipe.passes);
      else {
        el("plate-palette").value = motifs.find(m => m.id === selected).palette;
        await open(recipe);
      }
    } catch (error) {status(error.message);}
  };
  async function refresh() {
    render?.abort();
    lastBlob = null;
    const {recipe,focus,cycles} = current();
    if (!recipe || el("story-page").hidden) return;
    el("print").disabled = true;
    const job = new AbortController();
    render = job;
    status("Tirage de la planche…");
    el("art-print").hidden = true;
    try {
      const res = await request("plate",{recipe,focus,cycles,palette:el("plate-palette").value,
        azimuth:Number(el("plate-angle").value),exaggeration:Number(el("plate-relief").value)},job.signal);
      const blob = await res.blob();
      if (job.signal.aborted) return;
      if (url) URL.revokeObjectURL(url);
      url = URL.createObjectURL(blob);
      lastBlob = blob;
      el("print").disabled = false;
      el("art-print").src = url;
      el("art-print").hidden = false;
      status("");
    } catch (error) { if (!job.signal.aborted) status(error.message); }
  }
  for(const id of ["plate-palette","plate-angle","plate-relief"]) el(id).onchange = refresh;
  return {refresh, canPrint: () => Boolean(lastBlob), exportPrint() {
    if(lastBlob) download(lastBlob, "iter-worldgen-"+el("plate-palette").value+".png");
  }, async start(preset) {
    const response = await fetch("/api/v1/catalog");
    if (!response.ok) throw Error("Catalogue indisponible.");
    const catalog = await response.json();
    registerModels(catalog.terrain_models);
    motifs = catalog.motifs;
    for (const motif of motifs) {
      const button = document.createElement("button"), thumbnail = document.createElement("img");
      button.type = "button";
      button.dataset.motif = motif.id;
      thumbnail.src = "/gallery/"+motif.id+".webp";
      thumbnail.alt = "";
      button.append(thumbnail, document.createTextNode(motif.title));
      button.onclick = () => { selected=motif.id; select(); };
      el("story-motifs").append(button);
    }
    selected = motifs.some(m=>m.id===preset) ? preset : motifs[0].id;
    select();
    el("plate-palette").value = motifs.find(m => m.id === selected).palette;
    return composition();
  }};
}
