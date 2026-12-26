import type { NavpointRecord } from "../../types";
import { loadWasmModule } from "./helpers";

// The channels of DME and TACAN, and the completion of a navaid with the
// records of other sources (no data needed).
const wasmModule = await loadWasmModule();

const close = (a: number | undefined, b: number) => a !== undefined && Math.abs(a - b) < 1e-6;
if (!close(wasmModule.channelFrequency("82Y"), 113.55) || !close(wasmModule.channelFrequency("117Y"), 117.05)) {
  throw new Error("[navaid] unexpected frequencies of channels 82Y, 117Y");
}
if (wasmModule.frequencyChannel(116.8) !== "115X" || wasmModule.channelFrequency("ABC") !== undefined) {
  throw new Error("[navaid] unexpected channel of 116.8");
}

const sia: NavpointRecord = {
  code: "CGN",
  identifier: "CGN",
  kind: "navaid",
  latitude: 49.0,
  longitude: 2.5,
  source: "sia_france",
  type: "DME",
  channel: "82Y",
};
const xplane: NavpointRecord = {
  code: "CGN",
  identifier: "CGN",
  kind: "navaid",
  latitude: 49.0001,
  longitude: 2.5001,
  source: "xplane",
  type: "VOR/DME",
  frequency: 115.35,
};
// the official source wins: a DME stays a DME, with the frequency of its channel
const cgn: NavpointRecord = wasmModule.completeNavpoint(sia, [xplane]);
if (cgn.type !== "DME" || cgn.channel !== "82Y" || !close(cgn.frequency, 113.55)) {
  throw new Error(`[navaid] unexpected completion of CGN: ${JSON.stringify(cgn)}`);
}
// an open source fills the frequency of a point without frequency nor channel
const vor: NavpointRecord = { ...sia, code: "ABC", type: "VOR/DME", channel: undefined, source: "eurocontrol" };
const abc: NavpointRecord = wasmModule.completeNavpoint(vor, [{ ...xplane, code: "ABC", frequency: 113.0 }]);
if (abc.type !== "VOR/DME" || !close(abc.frequency, 113.0) || abc.channel !== "77X") {
  throw new Error(`[navaid] unexpected completion of ABC: ${JSON.stringify(abc)}`);
}
console.log("navaid.spec.ts passed");
