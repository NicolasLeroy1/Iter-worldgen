// Named views belong to the project. Pixel references stay in the open session.
const get = id => document.getElementById("project-" + id);
const labels = {map:"Carte", "3d":"Relief 3D", caves:"Cavités et racines", voxels:"Voxels", section:"Coupe"};

function copyCanvas(source) {
  const copy = document.createElement("canvas");
  copy.width = source.width; copy.height = source.height;
  const ctx=copy.getContext("2d");
  ctx.fillStyle="#edece5"; ctx.fillRect(0,0,copy.width,copy.height); ctx.drawImage(source,0,0);
  return copy;
}

export function projectViews({read, recall, hold, bookmarks, save, capture, ready, needsSurvey, requestSurvey, download, filename}) {
  const dialog = get("review-dialog"), select = get("saved-view"), name = get("view-name");
  const board = get("review-board"), slider = get("review-wipe"), status = get("review-status");
  const pendingMessage = "Affichez un cycle calculé à pleine résolution pour le capturer.";
  let reference, candidate;
  const describe = view => labels[view.mode] + " · cycle " + view.cycle
    + (view.mode === "map" ? " · " + (get("layer").querySelector('option[value="'+CSS.escape(view.layer)+'"]')?.textContent || view.layer) : "");
  function displayList(preferred = select.value) {
    select.replaceChildren(...bookmarks().map(b => new Option(b.name + " · cycle " + b.cycle,b.name)));
    if (bookmarks().some(b => b.name === preferred)) select.value = preferred;
    sync();
  }
  function sync() {
    const canCapture = ready(), hasView = Boolean(select.value);
    get("review-sample").hidden = !needsSurvey();
    if (canCapture && status.textContent===pendingMessage) status.textContent="";
    else if (!canCapture && !status.textContent) status.textContent=pendingMessage;
    get("view-add").disabled = !canCapture || !name.value.trim();
    get("view-update").disabled = !canCapture || !hasView;
    get("view-recall").disabled = get("view-remove").disabled = select.disabled = !hasView;
    get("ref-set").disabled = get("capture-png").disabled = !canCapture;
    get("ref-compare").disabled = !canCapture || !reference;
    get("ref-clear").disabled = get("ref-frame").disabled = !reference;
    get("review-result").hidden = !candidate;
    get("ref-info").textContent = reference ? "A · " + reference.label : "";
    get("review-b-label").textContent = candidate ? "B · " + candidate.label : "";
  }
  function draw() {
    if (!candidate) return;
    const a=reference.image, b=candidate.image, ctx=board.getContext("2d");
    const pair=get("review-layout").value==="pair";
    board.width=pair ? 2*b.width : b.width;
    board.height=b.height;
    const cut=pair ? b.width : Math.round(b.width*slider.valueAsNumber/100);
    ctx.drawImage(b,pair ? b.width : 0,0);
    ctx.save(); ctx.beginPath(); ctx.rect(0,0,cut,board.height); ctx.clip();
    ctx.fillStyle="#edece5"; ctx.fillRect(0,0,board.width,board.height);
    const scale=Math.min(b.width/a.width,b.height/a.height);
    ctx.drawImage(a,(b.width-a.width*scale)/2,(b.height-a.height*scale)/2,a.width*scale,a.height*scale);
    ctx.restore();
    if (!pair && cut>0 && cut<b.width) {
      ctx.fillStyle="#f5f2e8"; ctx.fillRect(cut-1,0,2,board.height);
    }
    get("wipe-value").textContent = slider.value + " % A";
    get("wipe-controls").hidden=pair;
  }
  function snap() {
    if (!ready()) throw Error("Attendez l’affichage du cycle demandé à pleine résolution.");
    const view=read();
    return {image:copyCanvas(capture()), label:describe(view), view};
  }
  function png(canvas, suffix) {
    const file = filename() + "-" + suffix + ".png";
    canvas.toBlob(blob => {
      if (blob) download(blob,file);
      else status.textContent="L’image n’a pas pu être enregistrée.";
    }, "image/png");
  }
  function act(id, fn) {
    get(id).onclick = () => {
      status.textContent="";
      try { fn(); } catch (error) {status.textContent=error.message;}
      sync();
    };
  }
  get("review-open").onclick = () => {
    status.textContent="";
    displayList(); dialog.showModal();
  };
  get("review-close").onclick = () => dialog.close();
  get("review-sample").onclick = requestSurvey;
  name.oninput = select.onchange = sync;
  get("view-form").onsubmit = event => {
    event.preventDefault();
    const title=name.value.trim();
    if (!title || !ready()) return;
    if (bookmarks().some(b => b.name===title)) {status.textContent="Ce nom de cadrage existe déjà."; return;}
    save([...bookmarks(),{...read(),name:title}]); name.value=""; displayList(title);
    status.textContent="Cadrage enregistré dans le projet.";
  };
  act("view-update", () => {
    save(bookmarks().map(b => b.name===select.value ? {...read(),name:b.name} : b));
    status.textContent="Cadrage actualisé.";
  });
  act("view-recall", () => {
    const b=bookmarks().find(b => b.name===select.value);
    if (b) { recall(b,get("recall-cycle").checked); dialog.close(); }
  });
  act("view-remove", () => {save(bookmarks().filter(b => b.name!==select.value)); displayList();});
  act("ref-set", () => {reference=snap(); hold(reference.view); candidate=null; dialog.close();});
  act("ref-frame", () => {recall(reference.view,false); dialog.close();});
  act("ref-compare", () => {candidate=snap(); slider.value=50; draw();});
  act("ref-clear", () => {reference=candidate=null;});
  act("capture-png", () => {const s=snap(); png(s.image,s.view.mode+"-c"+s.view.cycle);});
  act("review-png", () => png(board,"comparaison-c"+reference.view.cycle+"-c"+candidate.view.cycle));
  slider.oninput = draw;
  get("review-layout").onchange = draw;
  return {
    sync() {if (dialog.open) sync();},
    reset() {reference=candidate=null; name.value=""; dialog.close();},
  };
}
