// Test framing and comparison through the editor, including .iwg exchange.
export async function checkArtistViews(frame, navigate, waitFor) {
  await navigate("/?project=volcanic-ridge");
  const win=frame.contentWindow, doc=frame.contentDocument;
  const get=id => doc.getElementById("project-"+id);
  const local=(type,props={}) => new win.Event(type,{bubbles:true,...props});
  const project={format:"iter-worldgen-project",revision:1,view:{cycles:0},
    recipe:{title:"Étude de cadrage",model:"workbench",revision:1,variation:7,width:17,height:17,pitch:4,
      passes:[{id:"vent",kind:"vent",cycles:5,strength:4,x:0,z:0,radius:40,bearing:0}]}};
  const transfer=new win.DataTransfer();
  get("mode-pipeline").click();
  transfer.items.add(new win.File([JSON.stringify(project)],"framing.json"));
  get("file").files=transfer.files;
  get("file").dispatchEvent(local("change"));
  await waitFor(() => get("name").value===project.recipe.title);
  const open=() => get("review-open").click();
  const close=() => get("review-close").click();
  const ready=() => waitFor(() => !get("ref-set").disabled);
  const bookmark=name => {
    get("view-name").value=name;
    get("view-name").dispatchEvent(local("input"));
    get("view-form").requestSubmit();
    if (get("saved-view").value!==name) throw Error("Failed to remember "+name);
  };
  const recover=(await import("/recovery.js")).recover;
  open();
  if (get("review-sample").hidden || !get("ref-set").disabled) throw Error("A stale pipeline frame was available for capture");
  get("review-sample").click();
  await ready(); close(); get("mode-step").click();
  get("map-in").click();
  get("map-pan").click();
  get("map").dispatchEvent(new win.KeyboardEvent("keydown",{key:"ArrowRight",bubbles:true}));
  get("map-pan").click();
  open(); bookmark("Embouchure");
  const mapBookmark=(await recover()).view.bookmarks[0];
  if (mapBookmark.map.zoom!==2 || !(mapBookmark.map.center[0]>0))
    throw Error("The panned map was saved at the wrong framing");
  get("ref-set").click();
  get("playhead").value=5;
  get("playhead").dispatchEvent(local("input"));
  open(); await ready();
  get("ref-compare").click();
  if (get("review-result").hidden || !get("review-b-label").textContent.includes("cycle 5"))
    throw Error("The review did not use the requested cycle");
  const board=get("review-board"), slider=get("review-wipe");
  function side(percent) {
    slider.value=percent;
    slider.dispatchEvent(local("input"));
    return board.getContext("2d").getImageData(0,0,board.width,board.height).data;
  }
  const a=side(100), b=side(0);
  if (!a.some((v,i)=>v!==b[i])) throw Error("Both ends of the wipe showed identical terrain");
  slider.value=40; slider.dispatchEvent(local("input"));
  const mix=board.getContext("2d").getImageData(0,0,board.width,board.height).data;
  for (const x of [Math.floor(board.width*.25),Math.floor(board.width*.75)]) {
    const data=x<board.width*.4 ? a : b;
    for (let y=0;y<board.height;y++) {
      const i=4*(y*board.width+x);
      if (mix[i]!==data[i]) throw Error("A/B split drew the wrong side");
    }
  }
  const width=board.width;
  get("review-layout").value="pair"; get("review-layout").dispatchEvent(local("change"));
  if (board.width!==2*width || !get("wipe-controls").hidden) throw Error("Side-by-side clipped a frame");
  for (const [image,offset] of [[a,0],[b,width]]) {
    const side=board.getContext("2d").getImageData(offset,0,width,board.height).data;
    if (!side.every((v,i)=>v===image[i])) throw Error("Side-by-side changed the rendered pixels");
  }
  let capture;
  const click=win.HTMLAnchorElement.prototype.click;
  win.HTMLAnchorElement.prototype.click=function() {capture={name:this.download,blob:fetch(this.href).then(r=>r.blob())};};
  try {
    get("review-png").click();
    await waitFor(() => capture);
    const blob=await capture.blob, png=await createImageBitmap(blob);
    if (!capture.name.endsWith(".png") || blob.type!=="image/png" || png.width!==board.width || png.height!==board.height)
      throw Error("Comparison PNG has the wrong format or dimensions");
    png.close();
  } finally {win.HTMLAnchorElement.prototype.click=click;}
  get("review-close").click();
  get("map-fit").click();
  open(); get("view-recall").click();
  await waitFor(() => get("playhead").value==="0");
  doc.querySelector('[data-project-view="3d"]').click();
  open(); await ready(); bookmark("Roche");
  get("ref-set").click();
  const orbit=get("orbit");
  orbit.dispatchEvent(new win.KeyboardEvent("keydown",{key:"ArrowLeft",bubbles:true}));
  open(); bookmark("Rotation");
  const poses=(await recover()).view.bookmarks;
  if (poses[1].camera.yaw===poses[2].camera.yaw) throw Error("Orbit did not record the changed angle");
  get("saved-view").value="Roche"; get("view-recall").click();
  open(); await ready(); bookmark("Retour");
  if (JSON.stringify((await recover()).view.bookmarks[3].camera)!==JSON.stringify(poses[1].camera))
    throw Error("Recalling the camera changed its world-space pose");
  close();
  doc.querySelector('[data-project-view="section"]').click();
  open(); await ready(); bookmark("Faille"); get("ref-set").click();
  if (get("section-fit").hidden) throw Error("The frozen section did not lock its elevation scale");
  get("section-fit").click();
  doc.querySelector('[data-project-tab="terrain"]').click();
  const voxel=get("voxel-form");
  voxel.closest("details").open=true;
  voxel.elements.cy.value=3.5; voxel.elements.step.value=.375; voxel.elements.orbit.click();
  open(); await ready(); bookmark("Sous-sol");
  const subsurface=(await recover()).view.bookmarks.at(-1);
  if (subsurface.mode!=="voxels" || subsurface.tile.pitch!==.375 || subsurface.tile.center[1]!==3.5)
    throw Error("The voxel bookmark lost its world-space resolution or altitude");
  close(); voxel.elements.cy.value=45; voxel.elements.step.value=2;
  doc.querySelector('[data-project-view="section"]').click();
  open(); get("saved-view").value="Sous-sol"; get("view-recall").click();
  open(); await ready();
  if (voxel.elements.step.valueAsNumber!==.375 || voxel.elements.cy.valueAsNumber!==3.5)
    throw Error("Voxel sculpting did not return to the bookmarked window");
  const docWithViews=await recover();
  const saved=await fetch("/api/v2/project/save",{method:"POST",headers:{"Content-Type":"application/json"},
    body:JSON.stringify({project:docWithViews})});
  const reopened=await fetch("/api/v2/project/open",{method:"POST",body:await saved.blob()});
  if (!saved.ok || !reopened.ok || (await reopened.json()).project.view.bookmarks.length!==6)
    throw Error("The saved views did not survive native project exchange");
  close();
}
