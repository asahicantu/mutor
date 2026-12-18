import assert from "node:assert/strict";
// @ts-expect-error node needs the .ts extension
import { barBeat } from "./time.ts";

const beats = [0.5, 1, 1.5, 2, 2.5, 3];
const downs = [1, 2.5];
assert.equal(barBeat(1, beats, downs), "1.1");
assert.equal(barBeat(1.5, beats, downs), "1.2");
assert.equal(barBeat(2.5, beats, downs), "2.1");
assert.equal(barBeat(0.7, beats, downs), "0.2");
assert.equal(barBeat(0.2, beats, downs), "0.1");
assert.equal(barBeat(5, [], []), "—");
console.log("time ok");
