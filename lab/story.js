import {paint} from "./map.js";
const el = id => document.getElementById(id);
const view = () => el("story-view").value;
const metric = n => Math.round(n).toLocaleString("fr-FR");
async function request(path, body, signal) {
  const res = await fetch("/api/v1/" + path, {method:"POST", headers:{"Content-Type":"application/json"}, body:JSON.stringify(body), signal});
  if (!res.ok) throw Error(await res.text());
  return res;
}

export function studio({current, open, append, status, download, registerModels, setView, redraw}) {
  const motifs = new Map();
  let selected, render, url, lastBlob, changeMap, own = 0;
  const n = key => el("story-"+key).valueAsNumber;
  const geometry = () => ({x:n("x"), z:n("z"), radius:n("radius"), bearing:n("bearing")});
  function footprints() {
    if (!selected) return [];
    const {x,z,radius,bearing} = geometry(), angle=bearing*Math.PI/180;
    return selected.value.steps.filter(s=>s.reach>0).map(s=>({
      kind:"sculpt", x:x+radius*(s.along*Math.sin(angle)+s.across*Math.cos(angle)),
      z:z+radius*(-s.along*Math.cos(angle)+s.across*Math.sin(angle)),
      radius:s.reach*radius, bearing:bearing+s.turn
    })).filter(f=>[f.x,f.z,f.radius,f.bearing].every(Number.isFinite) && f.radius > 0);
  }
  function cost() {
    if (!selected) return;
    const steps=selected.value.steps, {recipe,data}=current();
    const cycles=steps.reduce((a,s)=>a+Math.max(1,Math.round(s.cycles*n("duration")/100)),0);
    const used=(recipe?.passes||[]).reduce((a,p)=>a+p.cycles,0);
    const points=footprints();
    let hint="";
    if (data && points.length) {
      const [x,z]=data.origin;
      const outside=points.filter(p=>Math.hypot(p.x-Math.max(x,Math.min(x+data.width*data.pitch,p.x)),
        p.z-Math.max(z,Math.min(z+data.height*data.pitch,p.z)))>=p.radius).length;
      if (outside) hint=" · "+outside+" emprise(s) hors de la carte affichée";
    }
    el("story-cost").textContent=cycles+" cycles · "+used+" / 128 déjà utilisés"+hint;
    el("append-story").disabled=cycles+used>128 || steps.length+(recipe?.passes?.length||0)>20;
  }
  function chapters() {
    const field=el("motif-source"), previous=field.value;
    const steps=current().recipe?.passes || [];
    field.replaceChildren(new Option("Suite entière", "all"));
    for(let i=0;i<steps.length;) {
      const first=i, chapter=steps[i++].chapter;
      while(i<steps.length && steps[i].chapter===chapter) i++;
      if(chapter) field.add(new Option(chapter+" · "+(first+1)+"–"+i,first+"-"+i));
    }
    if([...field.options].some(o=>o.value===previous)) field.value=previous;
  }
  function choose(entry) {
    selected=entry;
    for (const item of motifs.values()) item.button.setAttribute("aria-pressed",String(item===entry));
    el("story-event").textContent=entry.value.event;
    el("story-trace").textContent=entry.value.trace;
    el("story-substrate").value=entry.value.substrate ?? 0;
    cost(); redraw();
  }
  function register(value, library) {
    const key=library ? value.id : "local-"+(++own);
    const button=document.createElement("button");
    button.type="button";
    if(library) {
      const img=document.createElement("img");
      img.src="/gallery/"+value.id+".webp"; img.alt="";
      button.append(img);
    }
    button.append(document.createTextNode(value.title));
    const entry={value,button,key,library};
    button.onclick=()=>choose(entry);
    motifs.set(key,entry); el("story-motifs").append(button);
    return entry;
  }
  async function composition() {
    return (await request("compose",{motif:selected.library ? selected.key : selected.value,
      variation:current().recipe?.variation ?? 824719,...geometry(),intensity:n("intensity"),
      duration:n("duration")/100,substrate:Number(el("story-substrate").value)})).json();
  }
  el("story-form").oninput=()=>{cost();redraw();};
  el("story-form").onsubmit=async e=>{
    e.preventDefault();
    try {
      const recipe=await composition();
      if(e.submitter?.id==="append-story") await append(recipe.passes);
      else {el("plate-palette").value=selected.value.palette;await open(recipe);}
    } catch(error) {status(error.message);}
  };
  el("story-place").onclick=()=>{el("story-view").value="placement";setView();el("map").focus();};
  el("story-view").onchange=setView;
  el("blank-study").onclick=()=>open({model:"workbench", revision:1, variation:current().recipe.variation,
    substrate:Number(el("story-substrate").value), passes:[]});
  el("open-motif").onclick=()=>el("motif-file").click();
  el("motif-file").onchange=async e=>{
    try {
      const file=e.target.files[0]; if(!file) return;
      if(file.size>32768) throw Error("Le motif dépasse 32 Kio.");
      const motif=JSON.parse(await file.text());
      // Validate at its authored frame, even when the current placement is off the map.
      await request("compose",{motif});
      choose(register(motif,false));
      if(motif.frame) for(const key of ["x","z","radius","bearing"]) {
        if(key in motif.frame) el("story-"+key).value=motif.frame[key];
      }
      cost();redraw();status("");
    } catch(error) {status(error.message);} finally {e.target.value="";}
  };
  el("capture-form").onsubmit=async e=>{
    e.preventDefault();
    try {
      const {recipe}=current();
      const source=el("motif-source").value;
      const passes=source==="all" ? recipe.passes : recipe.passes.slice(...source.split("-").map(Number));
      const motif=await (await request("capture",{passes,title:el("motif-title").value,
        event:el("motif-event").value,trace:el("motif-trace").value,...geometry(),
        palette:el("plate-palette").value,substrate:recipe.substrate ?? 0})).json();
      choose(register(motif,false));
      download(new Blob([JSON.stringify(motif,null,2)+"\n"],{type:"application/json"}),"terrain-motif.json");
    } catch(error) {status(error.message);}
  };
  async function refresh() {
    render?.abort(); lastBlob=null; changeMap=null;
    const {recipe,data,focus,cycles}=current();
    if(!recipe || el("story-page").hidden) return;
    cost();chapters();
    if(view()==="placement") {status("");redraw();return;}
    const job=new AbortController();render=job;
    const trace=view()==="traces";
    el("trace-summary").textContent="";
    el("print").disabled=true;
    status(trace?"Comparaison des deux reliefs…":"Tirage de la planche…");
    el("art-print").hidden=true;
    try {
      if(trace) {
        const end=cycles<0 ? (recipe.passes || []).reduce((a,p)=>a+p.cycles,0) : cycles;
        const field=el("trace-start");
        field.max=end;field.value=Math.min(end,Math.max(0,Math.floor(field.valueAsNumber || 0)));
        const report=await (await request("compare",{recipe,focus,start:field.valueAsNumber,end:cycles,include_field:true},job.signal)).json();
        if(job.signal.aborted) return;
        const bytes=Uint8Array.from(atob(report.delta),c=>c.charCodeAt(0));
        changeMap=paint({...data,sculpt:new Float32Array(bytes.buffer)},"sculpt",315);
        el("trace-summary").textContent="Cycles "+report.start+" → "+report.end+" · "+metric(report.affected_m2)+" m² modifiés d’au moins 10 cm · "+
          metric(report.emerged_m2)+" m² émergés · "+metric(report.submerged_m2)+" m² submergés · ocre : perte, vert : gain";
        redraw();
      } else {
        const res=await request("plate",{recipe,focus,cycles,palette:el("plate-palette").value,
          azimuth:Number(el("plate-angle").value),exaggeration:Number(el("plate-relief").value)},job.signal);
        const blob=await res.blob();
        if(job.signal.aborted) return;
        if(url) URL.revokeObjectURL(url);
        url=URL.createObjectURL(blob); lastBlob=blob;
        el("art-print").src=url; el("art-print").hidden=false;
      }
      el("print").disabled=false;
      const missed=data.budgets.filter(b=>b.cells===0).length;
      status(missed ? missed+" opération(s) sans terrain actif dans le domaine." : "");
    } catch(error) {if(!job.signal.aborted) status(error.message);}
  }
  for(const id of ["plate-palette","plate-angle","plate-relief","trace-start"]) el(id).onchange=refresh;
  return {refresh, footprints, changeMap:()=>changeMap, canPrint:()=>view()==="placement" || Boolean(lastBlob || changeMap),
    place(p) {
      if(el("story-page").hidden || view()!=="placement") return false;
      const [x,z]=p.map(Math.round);
      if(Math.max(Math.abs(x),Math.abs(z))>32768) {status("Centre hors des limites de la recette.");return true;}
      el("story-x").value=x;el("story-z").value=z;cost();return true;
    },
    exportPrint() {if(lastBlob) download(lastBlob,"iter-worldgen-"+el("plate-palette").value+".png");},
    async start(preset) {
      const response=await fetch("/api/v1/catalog");
      if(!response.ok) throw Error("Catalogue indisponible.");
      const catalog=await response.json();registerModels(catalog.terrain_models);
      const substrate=catalog.terrain_models.find(m=>m.id==="workbench").controls.find(c=>c.key==="substrate");
      substrate.choices.forEach((v,i)=>el("story-substrate").add(new Option(v,String(i))));
      for(const motif of catalog.motifs) register(motif,true);
      choose(motifs.get(preset) || motifs.values().next().value);
      el("plate-palette").value=selected.value.palette;
      return composition();
    }};
}
