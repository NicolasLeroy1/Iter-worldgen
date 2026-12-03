import test from "node:test";
import assert from "node:assert/strict";
import { slopeAngles, terrainMask } from "../lab/terrain-masks.js";

const limits = {heightMin:-Infinity,heightMax:Infinity,heightFeather:0,
  slopeMin:-Infinity,slopeMax:Infinity,slopeFeather:0,combine:"replace",invert:false};

test("a planar slope has the same bearing-independent angle at the centre, edges and corners", () => {
  for (const pitch of [.5, 2, 8]) {
    const width=7, height=4;
    const elevation=Float32Array.from({length:width*height}, (_,i) =>
      0.6*pitch*(i%width) - 0.8*pitch*Math.floor(i/width) + 35);
    const angles=slopeAngles({width,height,pitch,elevation});
    assert.ok(angles.every(v => Math.abs(v-45) < .001));
  }
});

test("influence intersects feathered height and slope ranges; inversion complements the result", () => {
  const alt=Float32Array.of(0,1,2,3,4), slope=Float32Array.of(45,45,46,46,40);
  const falloff={...limits,heightMin:2,heightMax:2,heightFeather:2,
    slopeMin:45,slopeMax:45,slopeFeather:2};
  for (const [invert,expected] of [[false,[0,128,128,64,0]], [true,[255,128,128,191,255]]]) {
    const result=terrainMask(alt,slope,{...falloff,invert},"influence");
    assert.deepEqual([...result.values],expected);
    assert.equal(result.changed,expected.filter(v=>v!==255).length);
    assert.equal(result.equivalentCells,expected.reduce((a,b)=>a+b)/255);
  }
  assert.deepEqual([...terrainMask(alt,slope,falloff,"protection").values],[0,0,0,0,0]);
});

test("mask combinations preserve painted inputs and binary protection values", () => {
  const alt=Float32Array.of(0,1,2), existing=Uint8Array.of(100,50,128);
  const range={...limits,heightMin:1,heightMax:2};
  for (const [combine,expected] of Object.entries({
      replace:[0,255,255],union:[100,255,255],intersect:[0,50,128],exclude:[100,0,0]})) {
    assert.deepEqual([...terrainMask(alt,null,{...range,combine},"influence",existing).values],expected);
  }
  assert.deepEqual([...existing],[100,50,128]);
  const protectedMask=Uint8Array.of(1,0,17);
  const combined=terrainMask(alt,null,{...range,combine:"union"},"protection",protectedMask);
  assert.deepEqual([...combined.values],[1,255,17]);
  assert.equal(combined.changed,1);
});
