// The terrain and the section contacts share the survey's X/Z grid, in metres.
const minerals = [
  0xa9986b, 0xead8a3, 0xc7916d, 0x786f56, 0xaab29e, 0xe2dfb6,
  0x787985, 0x93929b, 0xc6ab86, 0xc1d9dc, 0x917762,
].map(hex => [hex >> 16, (hex >> 8) & 255, hex & 255].map(channel => channel / 255));
const waterColor = [0.24, 0.49, 0.52];
const caveColor = [0.78, 0.48, 0.23];
const verticesPerFace = 4;
const stride = 9;
const startYaw = 0.78;
const startPitch = 0.7;
const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

function bytes(field) {
  if (typeof field !== "string") return field;
  const raw = atob(field);
  const result = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i++) result[i] = raw.charCodeAt(i);
  return result;
}

function floats(field) {
  return typeof field === "string" ? new Float32Array(bytes(field).buffer) : field;
}

function terrainData(survey) {
  const {width, height, pitch, origin} = survey;
  const elevation = floats(survey.elevation);
  const water = floats(survey.water);
  const cover = bytes(survey.cover);
  const sections = floats(survey.sections) ?? [];
  const size = width * height;
  if (!Number.isInteger(width) || !Number.isInteger(height) || width < 2 || height < 2 ||
      width > 1025 || height > 1025 || !Number.isFinite(pitch) || pitch <= 0 ||
      elevation?.length !== size || cover?.length !== size * 4 ||
      (water && water.length !== size) || sections.length % 5) {
    throw new Error("Le relevé 3D est incomplet.");
  }
  let low = Infinity;
  let high = -Infinity;
  for (const altitude of elevation) {
    if (!Number.isFinite(altitude)) throw new Error("Altitude 3D non valide.");
    low = Math.min(low, altitude);
    high = Math.max(high, altitude);
  }
  const caves = new Map();
  for (let i = 0; i < sections.length; i += 5) {
    const cell = sections[i];
    const bottom = sections[i + 2];
    const ceiling = sections[i + 3];
    const material = sections[i + 4];
    if (material !== -1 || !Number.isInteger(cell) || cell < 0 || cell >= size) continue;
    const top = Math.min(ceiling, elevation[cell]);
    if (!Number.isFinite(bottom) || !Number.isFinite(top) || top <= bottom) continue;
    const interval = [bottom, top];
    if (caves.has(cell)) caves.get(cell).push(interval);
    else caves.set(cell, [interval]);
    low = Math.min(low, bottom);
  }
  for (const intervals of caves.values()) intervals.sort(([a], [b]) => a - b);
  return {
    width, height, pitch, elevation, water, cover, caves,
    centerY: (low + high) / 2,
    radius: Math.hypot(width * pitch, height * pitch, high - low) / 2,
    domain: [width, height, pitch, ...(origin ?? [])].join(","),
  };
}

function terrainGeometry(terrain) {
  const {width, height, pitch, elevation, water, cover, centerY} = terrain;
  const vertices = new Float32Array(width * height * stride);
  const indices = new Uint32Array((width - 1) * (height - 1) * 6);
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < width; col++) {
      const cell = row * width + col;
      const west = Math.max(col - 1, 0);
      const east = Math.min(col + 1, width - 1);
      const north = Math.max(row - 1, 0);
      const south = Math.min(row + 1, height - 1);
      const dx = (elevation[row * width + east] - elevation[row * width + west]) /
        ((east - west) * pitch);
      const dz = (elevation[south * width + col] - elevation[north * width + col]) /
        ((south - north) * pitch);
      const scale = 1 / Math.hypot(dx, 1, dz);
      const ground = minerals[cover[cell * 4 + 1]] ?? minerals[0];
      const depth = Math.max(water?.[cell] || 0, -elevation[cell]);
      const wet = clamp(depth / 9, 0, 0.85);
      const start = cell * stride;
      vertices[start] = (col - (width - 1) / 2) * pitch;
      vertices[start + 1] = elevation[cell] - centerY;
      vertices[start + 2] = (row - (height - 1) / 2) * pitch;
      vertices[start + 3] = -dx * scale;
      vertices[start + 4] = scale;
      vertices[start + 5] = -dz * scale;
      for (let channel = 0; channel < 3; channel++) {
        vertices[start + 6 + channel] = ground[channel] * (1 - wet) + waterColor[channel] * wet;
      }
      if (col < width - 1 && row < height - 1) {
        const index = (row * (width - 1) + col) * 6;
        const nextRow = cell + width;
        indices[index] = cell;
        indices[index + 1] = nextRow;
        indices[index + 2] = cell + 1;
        indices[index + 3] = cell + 1;
        indices[index + 4] = nextRow;
        indices[index + 5] = nextRow + 1;
      }
    }
  }
  return {vertices, indices};
}

// A cave side is visible only alongside the solid part of the neighbouring column.
function caveFaces(terrain, face) {
  const {width, height, pitch, elevation, caves, centerY} = terrain;
  const half = pitch / 2;
  for (const [cell, intervals] of caves) {
    const col = cell % width;
    const row = Math.floor(cell / width);
    const x = (col - (width - 1) / 2) * pitch;
    const z = (row - (height - 1) / 2) * pitch;
    const corners = [
      [x - half, z - half], [x + half, z - half],
      [x + half, z + half], [x - half, z + half],
    ];
    const neighbours = [
      row > 0 ? cell - width : -1,
      col < width - 1 ? cell + 1 : -1,
      row < height - 1 ? cell + width : -1,
      col > 0 ? cell - 1 : -1,
    ];
    const sideNormals = [[0, 0, 1], [-1, 0, 0], [0, 0, -1], [1, 0, 0]];
    for (const [bottom, ceiling] of intervals) {
      face(corners.map(([cx, cz]) => [cx, bottom - centerY, cz]), [0, 1, 0]);
      if (ceiling < elevation[cell]) {
        face(corners.map(([cx, cz]) => [cx, ceiling - centerY, cz]), [0, -1, 0]);
      }
      for (let side = 0; side < neighbours.length; side++) {
        const neighbour = neighbours[side];
        if (neighbour < 0) continue;
        const top = Math.min(ceiling, elevation[neighbour]);
        let floor = bottom;
        const [ax, az] = corners[side];
        const [bx, bz] = corners[(side + 1) % corners.length];
        const wall = (lo, hi) => face([
          [ax, lo - centerY, az], [bx, lo - centerY, bz],
          [bx, hi - centerY, bz], [ax, hi - centerY, az],
        ], sideNormals[side]);
        for (const [gapBottom, gapTop] of caves.get(neighbour) ?? []) {
          if (gapBottom >= top) break;
          if (gapBottom > floor) wall(floor, gapBottom);
          floor = Math.max(floor, gapTop);
        }
        if (top > floor) wall(floor, top);
      }
    }
  }
}

function caveGeometry(terrain) {
  let faces = 0;
  caveFaces(terrain, () => { faces++; });
  const vertices = new Float32Array(faces * verticesPerFace * stride);
  const indices = new Uint32Array(faces * 6);
  let vertex = 0;
  let index = 0;
  caveFaces(terrain, (corners, normal) => {
    indices.set([vertex, vertex + 1, vertex + 2, vertex, vertex + 2, vertex + 3], index);
    index += 6;
    for (const point of corners) {
      const start = vertex * stride;
      vertices.set(point, start);
      vertices.set(normal, start + 3);
      vertices.set(caveColor, start + 6);
      vertex++;
    }
  });
  return {vertices, indices};
}

const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
function unit(vector) {
  const length = Math.hypot(...vector);
  return vector.map(component => component / length);
}

function cameraAxes(offset) {
  const forward = unit(offset);
  const right = unit(cross([0, 1, 0], forward));
  const up = cross(forward, right);
  return {forward, right, up};
}

function viewMatrix(offset, target) {
  const {forward, right, up} = cameraAxes(offset);
  const eye = offset.map((axis, i) => axis + target[i]);
  return new Float32Array([
    right[0], up[0], forward[0], 0,
    right[1], up[1], forward[1], 0,
    right[2], up[2], forward[2], 0,
    -dot(right, eye), -dot(up, eye), -dot(forward, eye), 1,
  ]);
}

function projection(aspect, near, far) {
  const focal = 1 / Math.tan(Math.PI / 8);
  const inverse = 1 / (near - far);
  return new Float32Array([
    focal / aspect, 0, 0, 0, 0, focal, 0, 0,
    0, 0, (near + far) * inverse, -1, 0, 0, 2 * near * far * inverse, 0,
  ]);
}

function shader(gl, type, source) {
  const object = gl.createShader(type);
  gl.shaderSource(object, source);
  gl.compileShader(object);
  if (!gl.getShaderParameter(object, gl.COMPILE_STATUS)) {
    const error = gl.getShaderInfoLog(object);
    gl.deleteShader(object);
    throw new Error(error);
  }
  return object;
}

function program(gl) {
  const vertex = shader(gl, gl.VERTEX_SHADER, `#version 300 es
    layout(location = 0) in vec3 position;
    layout(location = 1) in vec3 normal;
    layout(location = 2) in vec3 material;
    uniform mat4 view;
    uniform mat4 projection;
    out vec3 shade;
    out vec3 pixelNormal;
    void main() {
      shade = material;
      pixelNormal = normal;
      gl_Position = projection * view * vec4(position, 1.0);
    }
  `);
  const fragment = shader(gl, gl.FRAGMENT_SHADER, `#version 300 es
    precision mediump float;
    uniform float opacity;
    in vec3 shade;
    in vec3 pixelNormal;
    out vec4 color;
    void main() {
      vec3 sun = normalize(vec3(0.42, 0.82, -0.39));
      float light = 0.58 + 0.42 * max(0.0, dot(normalize(pixelNormal), sun));
      color = vec4(shade * light, opacity);
    }
  `);
  const object = gl.createProgram();
  gl.attachShader(object, vertex);
  gl.attachShader(object, fragment);
  gl.linkProgram(object);
  gl.deleteShader(vertex);
  gl.deleteShader(fragment);
  if (!gl.getProgramParameter(object, gl.LINK_STATUS)) {
    const error = gl.getProgramInfoLog(object);
    gl.deleteProgram(object);
    throw new Error(error);
  }
  return object;
}

function upload(gl, {vertices, indices}) {
  const layout = gl.createVertexArray();
  const points = gl.createBuffer();
  const triangles = gl.createBuffer();
  gl.bindVertexArray(layout);
  gl.bindBuffer(gl.ARRAY_BUFFER, points);
  gl.bufferData(gl.ARRAY_BUFFER, vertices, gl.STATIC_DRAW);
  for (let attribute = 0; attribute < 3; attribute++) {
    gl.enableVertexAttribArray(attribute);
    gl.vertexAttribPointer(attribute, 3, gl.FLOAT, false, stride * 4, attribute * 12);
  }
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, triangles);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, indices, gl.STATIC_DRAW);
  gl.bindVertexArray(null);
  const count = indices.length;
  return {
    draw() {
      gl.bindVertexArray(layout);
      gl.drawElements(gl.TRIANGLES, count, gl.UNSIGNED_INT, 0);
    },
    destroy() {
      gl.deleteVertexArray(layout);
      gl.deleteBuffer(points);
      gl.deleteBuffer(triangles);
    },
  };
}

export function createTerrainViewport(canvas) {
  const gl = canvas.getContext("webgl2", {alpha: false, antialias: true});
  if (!gl) throw new Error("La vue orbitale nécessite WebGL 2.");
  const listeners = new AbortController();
  let source;
  let terrain;
  let ground;
  let voids;
  let shaderProgram;
  let uniforms;
  let frame = 0;
  let yaw = startYaw;
  let tilt = startPitch;
  let zoom = 1;
  let target = [0, 0, 0];
  let mode = "surface";
  let drag = null;
  let destroyed = false;
  const touchAction = canvas.style.touchAction;

  function initialize() {
    shaderProgram = program(gl);
    uniforms = Object.fromEntries(["view", "projection", "opacity"].map(name =>
      [name, gl.getUniformLocation(shaderProgram, name)]));
    gl.enable(gl.DEPTH_TEST);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    gl.clearColor(0.89, 0.90, 0.85, 1);
  }

  function cameraOffset(aspect) {
    const distance = terrain.radius * 2.45 * zoom / Math.min(aspect, 1);
    return [
      distance * Math.sin(yaw) * Math.cos(tilt),
      distance * Math.sin(tilt),
      distance * Math.cos(yaw) * Math.cos(tilt),
    ];
  }

  function render() {
    frame = 0;
    if (gl.isContextLost()) return;
    const {clientWidth, clientHeight} = canvas;
    if (!clientWidth || !clientHeight) return;
    const density = Math.min(devicePixelRatio || 1, 2);
    const width = Math.round(clientWidth * density);
    const height = Math.round(clientHeight * density);
    if (canvas.width !== width || canvas.height !== height) {
      canvas.width = width;
      canvas.height = height;
    }
    gl.viewport(0, 0, width, height);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    if (!ground) return;
    const aspect = width / height;
    const offset = cameraOffset(aspect);
    const distance = Math.hypot(...offset);
    gl.useProgram(shaderProgram);
    gl.uniformMatrix4fv(uniforms.view, false, viewMatrix(offset, target));
    gl.uniformMatrix4fv(uniforms.projection, false, projection(
      aspect, Math.max(0.05, distance / 1024), distance + terrain.radius * 5,
    ));
    if (mode === "caves" && terrain.caves.size) {
      voids ??= upload(gl, caveGeometry(terrain));
      gl.uniform1f(uniforms.opacity, 1);
      voids.draw();
      gl.enable(gl.BLEND);
      gl.depthMask(false);
      gl.uniform1f(uniforms.opacity, 0.27);
      ground.draw();
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    } else {
      gl.uniform1f(uniforms.opacity, 1);
      ground.draw();
    }
    gl.bindVertexArray(null);
  }

  function resize() {
    if (!frame && !destroyed) frame = requestAnimationFrame(render);
  }
  function reset() {
    yaw = startYaw;
    tilt = startPitch;
    zoom = 1;
    target = [0, 0, 0];
    resize();
  }
  function orbit(dx, dy) {
    yaw += dx;
    tilt = clamp(tilt + dy, -1.45, 1.45);
    resize();
  }
  function changeZoom(delta) {
    if (!terrain) return;
    const minZoom = Math.min(0.11, 2 * terrain.pitch / terrain.radius);
    zoom = clamp(zoom * Math.exp(delta), minZoom, 5);
    resize();
  }
  function pan(dx, dy) {
    if (!terrain || !canvas.clientHeight) return;
    const offset = cameraOffset(canvas.clientWidth / canvas.clientHeight);
    const {right, up} = cameraAxes(offset);
    const step = 2 * Math.hypot(...offset) * Math.tan(Math.PI / 8) / canvas.clientHeight;
    target = target.map((value, i) => clamp(
      value + step * (-right[i] * dx + up[i] * dy), -terrain.radius, terrain.radius,
    ));
    resize();
  }
  function on(event, handler, options) {
    canvas.addEventListener(event, handler, {...options, signal: listeners.signal});
  }

  initialize();
  canvas.style.touchAction = "none";
  const observer = new ResizeObserver(resize);
  observer.observe(canvas);
  on("webglcontextlost", event => event.preventDefault());
  on("webglcontextrestored", () => {
    initialize();
    ground = terrain ? upload(gl, terrainGeometry(terrain)) : null;
    voids = null;
    resize();
  });
  on("pointerdown", event => {
    if (drag || (event.button !== 0 && event.button !== 1)) return;
    if (event.button === 1) event.preventDefault();
    canvas.setPointerCapture(event.pointerId);
    drag = {id: event.pointerId, x: event.clientX, y: event.clientY, pan: event.button === 1};
  });
  on("pointermove", event => {
    if (drag?.id !== event.pointerId) return;
    const dx = event.clientX - drag.x;
    const dy = event.clientY - drag.y;
    if (drag.pan || event.shiftKey) pan(dx, dy);
    else orbit(-dx * 0.008, dy * 0.008);
    drag.x = event.clientX;
    drag.y = event.clientY;
  });
  on("lostpointercapture", event => {
    if (drag?.id === event.pointerId) drag = null;
  });
  on("wheel", event => {
    event.preventDefault();
    const step = event.deltaMode === 1 ? 18 : event.deltaMode === 2 ? canvas.clientHeight : 1;
    changeZoom(clamp(event.deltaY * step, -300, 300) * 0.0025);
  }, {passive: false});
  on("dblclick", reset);
  on("keydown", event => {
    switch (event.key) {
      case "ArrowLeft": orbit(-0.15, 0); break;
      case "ArrowRight": orbit(0.15, 0); break;
      case "ArrowUp": orbit(0, 0.15); break;
      case "ArrowDown": orbit(0, -0.15); break;
      case "+": case "=": changeZoom(-0.2); break;
      case "-": changeZoom(0.2); break;
      case "Home": reset(); break;
      default: return;
    }
    event.preventDefault();
  });
  resize();
  return {
    setSurvey(survey) {
      if (terrain && source === survey) return {hasCaves: terrain.caves.size > 0};
      const measured = terrainData(survey);
      const domainChanged = terrain?.domain !== measured.domain;
      const next = gl.isContextLost() ? null : upload(gl, terrainGeometry(measured));
      ground?.destroy();
      voids?.destroy();
      ground = next;
      voids = null;
      source = survey;
      terrain = measured;
      if (domainChanged) reset();
      else resize();
      return {hasCaves: terrain.caves.size > 0};
    },
    setMode(next) {
      mode = next === "caves" ? "caves" : "surface";
      resize();
    },
    resize,
    reset,
    destroy() {
      if (destroyed) return;
      destroyed = true;
      if (frame) cancelAnimationFrame(frame);
      observer.disconnect();
      listeners.abort();
      ground?.destroy();
      voids?.destroy();
      gl.deleteProgram(shaderProgram);
      canvas.style.touchAction = touchAction;
      ground = voids = terrain = source = null;
    },
  };
}
