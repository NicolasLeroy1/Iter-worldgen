// Run inside the same-origin editor fixture after its other project checks.
export async function checkArtistMasks(frame, waitFor) {
  const ui = frame.contentDocument, win = frame.contentWindow;
  const get = name => ui.getElementById("project-" + name);
  const event = type => new win.Event(type, {bubbles:true});
  const elevation = Float32Array.from({length:17 * 17}, (_, i) => (i % 17 - 8) * 2);
  const doc = {format:"iter-worldgen-project", revision:1,
    recipe:{model:"workbench", revision:1, title:"Mask slope test", variation:2, width:17, height:17, pitch:2, passes:[]},
    substrate:{origin:[-117,404], elevation:btoa(String.fromCharCode(...new Uint8Array(elevation.buffer)))},
    view:{cycles:0}};
  get("mode-pipeline").click();
  const files = new win.DataTransfer();
  files.items.add(new win.File([JSON.stringify(doc)],"mask-test.json", {type:"application/json"}));
  get("file").files = files.files;
  get("file").dispatchEvent(event("change"));
  await waitFor(() => get("name").value === doc.recipe.title && !get("open").disabled);
  ui.querySelector('[data-project-tab="masks"]').click();
  get("mask-kind").value = "influence";
  get("mask-kind").dispatchEvent(event("change"));
  get("mask-tool").value = "features";
  get("mask-tool").dispatchEvent(event("change"));
  const form = get("mask-features"), fields = form.elements;
  if (!fields.apply.disabled || fields.sample.hidden) throw Error("A stale survey can be used to author a mask");
  fields.heightMax.value = "8";
  fields.heightFeather.value = "4";
  fields.slopeMin.value = "44";
  fields.slopeMax.value = "46";
  fields.slopeMax.dispatchEvent(event("input"));
  fields.sample.click();
  await waitFor(() => !fields.apply.disabled && fields.sample.hidden);
  const {recover} = await import("/recovery.js");
  if ((await recover()).masks?.influence) throw Error("Feature preview wrote the project before Apply");
  form.requestSubmit();
  const authored = await recover();
  const actual = Uint8Array.from(atob(authored.masks.influence), ch => ch.charCodeAt(0));
  const expected = [0,0,0,0,0,0,0,128,255,255,255,255,255,128,0,0,0];
  if (!actual.every((v,i) => v === expected[i % 17])) throw Error("Wrong slope, elevation or feather in the saved mask");
  get("undo").click();
  if ((await recover()).masks.influence) throw Error("Undo kept the generated mask");
  get("redo").click();
  if ((await recover()).masks.influence !== authored.masks.influence) throw Error("Redo dropped the generated mask");

  get("mask-radius").value = "4";
  get("mask-strength").value = "50";
  get("mask-softness").value = "0";
  for (const target of [128,64]) {
    get("map").dispatchEvent(new win.KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
    const mask = atob((await recover()).masks.influence);
    if (mask.charCodeAt(8 * 17 + 8) !== target || mask.charCodeAt(8 * 17 + 12) !== 255)
      throw Error("A half-strength mask brush did not build up locally across separate strokes");
  }

  const saved = await fetch("/api/v2/project/save", {method:"POST", headers:{"Content-Type":"application/json"},
    body:JSON.stringify({project:authored})});
  const opened = await fetch("/api/v2/project/open", {method:"POST", body:await saved.blob()});
  if (!saved.ok || !opened.ok || (await opened.json()).project.masks.influence !== authored.masks.influence)
    throw Error("Feature mask did not survive .iwg exchange");

  const beforeImport = (await recover()).masks.influence;
  const external = get("mask-import"), images = new win.DataTransfer();
  // Seventeen rows of weight 37 with distinct northwest and southeast pixels.
  const png = "iVBORw0KGgoAAAANSUhEUgAAABEAAAARCAAAAAAeBhgmAAAAGUlEQVR4nGP8r8aAChhV0QQYmNAFRrLIWwCbygJYYeYeGwAAAABJRU5ErkJggg==";
  images.items.add(new win.File([Uint8Array.from(atob(png), c => c.charCodeAt(0))], "artist-mask.png", {type:"image/png"}));
  external.elements.file.files = images.files;
  external.requestSubmit();
  await waitFor(() => get("status").textContent.includes("artist-mask.png"));
  const imported = atob((await recover()).masks.influence);
  if (imported.length !== 289 || !Array.from(imported).every((c,i) => c.charCodeAt(0) === (i === 0 ? 255 : i === 288 ? 18 : 37)))
    throw Error("Imported mask changed its weights or orientation");
  get("undo").click();
  if ((await recover()).masks.influence !== beforeImport) throw Error("Undo did not restore the previous painted mask");
}
