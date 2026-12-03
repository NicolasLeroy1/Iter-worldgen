import { frame } from "./map.js";

// The renderer, brush cursor and picking all share this world-to-screen transform.
export function mapNavigation(canvas, controls, {survey, redraw, leaveBrush, frameBrush}) {
  let view, drag;
  const transform = () => frame(canvas, survey(), view);
  const clampZoom = value => Math.max(1, Math.min(128, value));

  function restore(framing) {
    view = framing;
    redraw();
  }
  function world(event) {
    const bounds = canvas.getBoundingClientRect();
    return transform().world(event.clientX - bounds.left, event.clientY - bounds.top);
  }
  function zoomBy(factor, anchor) {
    if (!survey()) return;
    const current = transform();
    const zoom = clampZoom(current.zoom * factor);
    const at = anchor ?? current.center;
    const center = at.map((v,k) => v + (current.center[k] - v) * current.zoom / zoom);
    restore({center, zoom});
  }
  function setPan(enabled) {
    controls.pan.setAttribute("aria-pressed", String(enabled));
    canvas.classList.toggle("panning", enabled);
  }
  controls.pan.onclick = () => {
    const enabled = !canvas.classList.contains("panning");
    if (enabled) leaveBrush();
    setPan(enabled);
    canvas.focus({preventScroll:true});
  };
  controls.in.onclick = () => zoomBy(2);
  controls.out.onclick = () => zoomBy(.5);
  controls.fit.onclick = () => restore();

  canvas.addEventListener("wheel", event => {
    if (!survey() || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? canvas.clientHeight : 1;
    const pixels = Math.max(-360, Math.min(360, event.deltaY * unit));
    zoomBy(Math.exp(-pixels * .0025), world(event));
  }, {passive:false});

  canvas.addEventListener("pointerdown", event => {
    const pan = event.button === 1 || event.button === 0 && (event.altKey || canvas.classList.contains("panning"));
    if (!survey() || !event.isPrimary || !pan) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    drag = {id:event.pointerId, x:event.clientX, y:event.clientY, frame:transform()};
    canvas.setPointerCapture(event.pointerId);
  }, true);
  canvas.addEventListener("pointermove", event => {
    if (event.pointerId !== drag?.id) return;
    event.stopImmediatePropagation();
    const {frame:f, x, y} = drag;
    restore({zoom:f.zoom, center:[
      f.center[0] - (event.clientX - x) / f.ppm,
      f.center[1] - (event.clientY - y) / f.ppm,
    ]});
  }, true);
  canvas.addEventListener("lostpointercapture", event => {
    if (drag?.id === event.pointerId) drag = undefined;
  });
  const arrows = {ArrowLeft:[-1,0], ArrowRight:[1,0], ArrowUp:[0,-1], ArrowDown:[0,1]};
  canvas.addEventListener("keydown", event => {
    if (!survey() || event.ctrlKey || event.metaKey || event.altKey) return;
    const key = event.key, direction = arrows[key];
    if (key === "Home") restore();
    else if (key.toLowerCase() === "f") frameBrush();
    else if (["+", "=", "-"].includes(key)) zoomBy(key === "-" ? .5 : 2);
    else if (direction && canvas.classList.contains("panning")) {
      const current = transform();
      restore({zoom:current.zoom, center:current.center.map((v,k) =>
        v + direction[k] * (k ? current.h : current.w) / current.ppm / 5)});
    } else return;
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);

  return {
    transform, world, restore, setPan,
    get view() { return view; },
    focus(center, radius) {
      const fit = frame(canvas, survey());
      restore({center, zoom:clampZoom(Math.min(fit.w, fit.h) / (3 * radius * fit.ppm))});
    },
  };
}
