import test from "node:test";
import assert from "node:assert/strict";
import {
  createBranch,
  createHistory,
  createThrottledSaver,
  commitState,
  evaluateDerivedField,
  evaluateFieldMask,
  listBranches,
  normalizeInfluence,
  redoState,
  removeInfluence,
  switchBranch,
  toggleInfluenceMute,
  undoState,
  upsertInfluence,
} from "../lab/ui/state.js";
import {
  COUPLED_INFLUENCE_KINDS,
  INFLUENCE_FIELD_SCOPE,
  PROCESS_GROUPS,
  processCategory,
} from "../lab/ui/inspector.js";

test("history branching isolates parallel timelines and preserves undo/redo", () => {
  const base = { project: { seed: 1, title: "Main" }, audition: false };
  let h = createHistory(base);
  h = commitState(h, { project: { seed: 2, title: "Main" }, audition: false });
  h = createBranch(h, "canyon-study");
  h = commitState(h, { project: { seed: 99, title: "Canyon" }, audition: false });

  assert.deepEqual(listBranches(h), ["main", "canyon-study"]);
  assert.equal(h.branches["canyon-study"].current.project.seed, 99);
  assert.equal(h.branches.main.current.project.seed, 2);

  const back = undoState(h);
  h = back.history;
  assert.equal(back.restored.project.seed, 2);
  const fwd = redoState(h);
  h = fwd.history;
  assert.equal(fwd.restored.project.seed, 99);

  const switched = switchBranch(h, "main");
  assert.equal(switched.restored.project.seed, 2);
});

test("influence reducers validate, upsert, mute, and remove cleanly", () => {
  let doc = { recipe: { model: "workbench", revision: 2 }, influences: [] };
  doc = upsertInfluence(doc, {
    id: "rain-1",
    kind: "orographic_rain",
    start_tick: 0,
    end_tick: 12,
    cadence: 2,
    priority: 0.75,
    field_mask: { field: "slope", min: 15, frozen: false },
  });
  assert.equal(doc.influences.length, 1);
  assert.equal(doc.influences[0].priority, 0.75);

  doc = toggleInfluenceMute(doc, "rain-1");
  assert.equal(doc.influences[0].muted, true);

  doc = upsertInfluence(doc, { id: "rain-1", kind: "orographic_rain", start_tick: 2, end_tick: 10 });
  assert.equal(doc.influences.length, 1);
  assert.equal(doc.influences[0].start_tick, 2);

  doc = removeInfluence(doc, "rain-1");
  assert.equal(doc.influences.length, 0);

  assert.throws(() => normalizeInfluence({ id: "", kind: "runoff" }));
  assert.throws(() => normalizeInfluence({ id: "bad", kind: "runoff", start_tick: 10, end_tick: 5 }));
});

test("throttled saver coalesces rapid calls and flushes latest payload", async () => {
  const saved = [];
  const saver = createThrottledSaver(async value => {
    saved.push(value);
  }, 40);
  saver.schedule("a");
  saver.schedule("b");
  await new Promise(resolve => setTimeout(resolve, 80));
  assert.deepEqual(saved, ["b"]);

  saver.schedule("c");
  await saver.flush("d");
  assert.deepEqual(saved, ["b", "d"]);
});

test("client-side derived fields and feathered masks evaluate slope, insolation, snow, and wetness", () => {
  const survey = {
    width: 3,
    height: 3,
    pitch: 10,
    elevation: new Float32Array([0, 0, 0, 10, 10, 10, 20, 20, 20]),
    water: new Float32Array([0, 0, 0, 0, 0.5, 0, 0, 0, 0]),
    rain: new Float32Array(9).fill(0.5),
    snow: new Float32Array([0, 0, 0, 0, 0, 0, 1.5, 2.0, 1.5]),
    water_table: new Float32Array([0, 0, 0, 0, 0.4, 0, 0, 0, 0]),
    cover: new Uint8Array(36),
    recipe: { sea_level: 0 },
  };
  const slope = evaluateDerivedField(survey, "slope");
  assert.equal(Math.round(slope[4]), 45);
  const ins = evaluateDerivedField(survey, "insolation");
  assert.ok(ins[4] >= 0 && ins[4] <= 1);
  const snow = evaluateDerivedField(survey, "snow_depth");
  assert.equal(snow[7], 2.0);
  const wetness = evaluateDerivedField(survey, "wetness");
  assert.ok(wetness[4] > wetness[0]);

  const mask = evaluateFieldMask(snow, { field: "snow_depth", min: 1.0, feather: 0.5, invert: false });
  assert.equal(mask[0], 0);
  assert.equal(mask[7], 255);
});

test("process groups cover all coupled influence kinds and field scopes resolve categories", () => {
  const grouped = new Set(PROCESS_GROUPS.flatMap(g => g.kinds));
  for (const kind of Object.keys(COUPLED_INFLUENCE_KINDS)) {
    assert.ok(grouped.has(kind), `Missing process group for ${kind}`);
  }
  assert.equal(processCategory("spring"), "hydro");
  assert.equal(processCategory("quarry"), "geo");
  assert.equal(processCategory("wildfire"), "eco");
  assert.equal(processCategory("wall"), "settle");
  assert.ok(INFLUENCE_FIELD_SCOPE.snowline_m.includes("glacier"));
});
