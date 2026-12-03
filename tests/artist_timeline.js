async function openCisternStudy(frame, navigate, waitFor) {
  await navigate("/?project=coastal-basin");
  const element = id => frame.contentDocument.getElementById("project-" + id);
  frame.contentDocument.querySelector('[data-project-tab="scenes"]').click();
  const card = () => element("scene-list").querySelector('[data-scene="stacked-caves"]');
  await waitFor(() => card());
  card().click();
  await waitFor(() => element("name").value === "Les deux citernes");
  await waitFor(() => {
    const canvas = element("cut");
    if (canvas.hidden) throw Error("The cistern study should open to its section");
    const x = Math.round((50 + canvas.width - 12) / 2) + 3;
    const pixels = canvas.getContext("2d").getImageData(x, 0, 1, canvas.height).data;
    let bands = 0, previous = false;
    for (let i = 0; i < pixels.length; i += 4) {
      const water = pixels[i] === 82 && pixels[i+1] === 143 && pixels[i+2] === 167;
      if (water && !previous) bands++;
      previous = water;
    }
    return bands === 2;
  });
  const title = element("name");
  title.value = "Étude des deux citernes";
  title.dispatchEvent(new frame.contentWindow.Event("change"));
  await navigate();
  await waitFor(() => card()?.getAttribute("aria-pressed") === "true");
  if (element("name").value !== "Étude des deux citernes")
    throw Error("The named cistern draft was replaced by " + element("name").value);
  const confirm = frame.contentWindow.confirm;
  try {
    frame.contentWindow.confirm = () => true;
    element("reset-scene").click();
    await waitFor(() => element("name").value === "Les deux citernes");
  } finally { frame.contentWindow.confirm = confirm; }
  element("review-open").click();
  if (element("saved-view").value !== "Coupe des citernes") throw Error("The restored section framing is missing");
  element("review-close").click();
}

// Exercise the timeline through the same file import and native replay as the studio.
export async function checkArtistTimeline(frame, navigate, waitFor) {
  await openCisternStudy(frame, navigate, waitFor);
  const win = frame.contentWindow;
  const doc = frame.contentDocument;
  const get = id => doc.getElementById("project-" + id);
  const included = id => doc.querySelector('[data-mute-id="' + id + '"]');
  const budgetShows = text => !get("event-budget").hidden && get("event-budget").textContent.includes(text);
  const project = {
    format:"iter-worldgen-project", revision:1, view:{cycles:4},
    recipe:{title:"Étude de la chronologie", model:"workbench", revision:1, variation:29, width:17, height:17, pitch:8,
      passes:[{id:"vent", kind:"vent", caption:"Cheminée", cycles:5, strength:4, x:0, z:0, radius:64, bearing:0}]},
    strokes:[{id:"grove", at:4, process:{kind:"forest", cycles:3, strength:1, x:0, z:0, radius:64, bearing:12}}]
  };
  get("mode-pipeline").click();
  const files = new win.DataTransfer();
  files.items.add(new win.File([JSON.stringify(project)], "audition.json", {type:"application/json"}));
  get("file").files = files.files;
  get("file").dispatchEvent(new win.Event("change", {bubbles:true}));
  await waitFor(() => get("name").value === project.recipe.title);
  const strokeTiming = included("grove").parentNode.querySelector("small").textContent;
  included("vent").click();
  await waitFor(() => budgetShows("4 cycles conservés"));
  if (get("playhead").value !== "4" || get("playhead").max !== "8" ||
      included("grove").parentNode.querySelector("small").textContent !== strokeTiming) {
    throw Error("Muting a pass changed the artist's playhead or the insertion point");
  }
  get("playhead").value = "3";
  get("playhead").dispatchEvent(new win.Event("input"));
  await waitFor(() => budgetShows("3 cycles conservés"));
  const shortcut = key => doc.activeElement.dispatchEvent(new win.KeyboardEvent("keydown", {key, ctrlKey:true, bubbles:true}));
  shortcut("z");
  await waitFor(() => included("vent").checked && budgetShows("Apport solide"));
  shortcut("y");
  await waitFor(() => !included("vent").checked && budgetShows("3 cycles conservés"));
  const form = get("event-form");
  form.elements.strength.value = "3";
  form.requestSubmit();
  if (included("vent").checked) throw Error("Editing a muted pass enabled it");
  get("mode-step").click();
  await waitFor(() => budgetShows("3 cycles conservés"));
  included("vent").click();
  await waitFor(() => budgetShows("Apport solide"));
  await checkSettlementBrush(frame, navigate, waitFor);
}

async function checkSettlementBrush(frame, navigate, waitFor) {
  await navigate("/?project=twinbank");
  const win = frame.contentWindow, ui = frame.contentDocument;
  const get = id => ui.getElementById("project-" + id);
  get("mode-step").click();
  get("new-event").click();
  const form = get("event-form"), fields = form.elements;
  for (const kind of ["building","town","port","ruin","road","farm","dune","succession","crystal"]) {
    fields.kind.value = kind;
    fields.kind.dispatchEvent(new win.Event("change"));
    if (fields.kind.value !== kind || !get("event-help").textContent.trim())
      throw Error("No artist control for " + kind);
    if (fields.max_road_grade_pct.disabled === ["building","town","port","road","farm"].includes(kind))
      throw Error("Road grade control has the wrong scope for " + kind);
    if (kind === "building") {
      fields.art_form.value = "tower";
      if (fields.art_form.value !== "tower" || fields.art_form.disabled || !fields.art_spread.disabled)
        throw Error("The building control cannot select a watchtower");
      fields.art_form.value = "refuge";
      if (fields.art_form.value !== "refuge") throw Error("The underground refuge form is missing");
    }
  }
  fields.kind.value = "farm";
  fields.kind.dispatchEvent(new win.Event("change"));
  for (const [key, value] of Object.entries({x:-220,z:260,cycles:8,strength:3,radius:180,bearing:65,max_road_grade_pct:12}))
    fields[key].value = String(value);
  await waitFor(() => !get("event-submit").disabled);
  form.requestSubmit();
  await waitFor(() => get("status").textContent.includes("résultat au cycle"));
  const {recover} = await import("/recovery.js");
  const draft = await recover("twinbank");
  const saved = draft.strokes.at(-1)?.process;
  if (saved?.kind !== "farm" || saved.bearing !== 65 || saved.x !== -220 || saved.max_road_grade_pct !== 12 ||
      !get("event-budget").textContent.includes("Chantiers ouverts"))
    throw Error("The authored farm did not survive native replay and draft recovery");
  await navigate("/?project=salt-haven");
  await waitFor(() => {
    const reading = frame.contentDocument.getElementById("project-probe").textContent;
    return /Accès portuaires ouverts \d+\/\d+/.test(reading) && reading.includes("Profondeur minimale") &&
      /Tirant d’eau (0,65|1,15) m/.test(reading);
  });
  await navigate("/?project=chalk-sanctuary");
  const chalk = frame.contentDocument, focus = chalk.getElementById("project-refuge-cut");
  await waitFor(() => !focus.hidden);
  focus.click();
  await waitFor(() => {
    const canvas = chalk.getElementById("project-cut");
    const reading = chalk.getElementById("project-probe").textContent;
    if (canvas.hidden || !reading.includes("chemin depuis la surface praticable")) return false;
    const pixels = canvas.getContext("2d").getImageData(0,0,canvas.width,canvas.height).data;
    let beams = 0;
    for (let k=0; k<pixels.length; k+=4) {
      if (pixels[k]===91 && pixels[k+1]===64 && pixels[k+2]===44) beams++;
    }
    return beams > 10;
  });
  const control = id => chalk.getElementById("project-" + id);
  control("review-open").click();
  control("view-name").value = "Charpente du refuge";
  control("view-name").dispatchEvent(new frame.contentWindow.Event("input"));
  control("view-form").requestSubmit();
  const mark = (await recover("chalk-sanctuary")).view.bookmarks.find(b => b.name === "Charpente du refuge");
  if (!(mark?.span_m > 0) || mark.mode !== "section") throw Error("The focused refuge section lost its width");
  control("review-close").click();
  focus.click();
  await waitFor(() => focus.textContent === "Cadrer l’abri en coupe");
  control("review-open").click();
  control("saved-view").value = mark.name;
  control("view-recall").click();
  await waitFor(() => focus.textContent === "Revoir toute la coupe");
}
