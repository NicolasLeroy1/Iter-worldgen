import test from "node:test";
import assert from "node:assert/strict";
import {
  createBranch,
  createHistory,
  createThrottledSaver,
  commitState,
  listBranches,
  normalizeInfluence,
  redoState,
  removeInfluence,
  switchBranch,
  toggleInfluenceMute,
  undoState,
  upsertInfluence,
} from "../lab/ui/state.js";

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
