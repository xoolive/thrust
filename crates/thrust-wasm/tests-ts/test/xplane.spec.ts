import type { AirwayRecord, NavpointRecord, XPlaneFilesInput } from "../../types";
import { loadWasmModule } from "./helpers";

// The navigation data of X-Plane, from the content of its files (short
// samples in the native format of X-Plane 11; no data needed).
const wasmModule = await loadWasmModule();

const files: XPlaneFilesInput = {
  fix: [
    "I",
    "1101 Version - data cycle 1901, build 20181230, metadata FixXP1101.",
    "",
    " 44.295277778    1.748888889  NARAK ENRT LF 2118994",
    " 44.000000000    1.500000000  FISTO ENRT LF 2118994",
    "99",
  ].join("\n"),
  nav: [
    "I",
    "1100 Version - data cycle 1901, build 20181230, metadata NavXP1100.",
    "",
    " 3  43.680833333    1.309805556      574    11770   130     -0.000  TOU ENRT LF TOULOUSE BLAGNAC VOR/DME",
    "12  43.680833333    1.309805556      574    11770   130      0.000  TOU ENRT LF TOULOUSE BLAGNAC VOR/DME",
    "99",
  ].join("\n"),
  awy: [
    "I",
    "1100 Version - data cycle 1901, build 20181230, metadata AwyXP1100.",
    "",
    "  TOU LF  3 FISTO LF 11 N 2 195 460 UN869",
    "FISTO LF 11 NARAK LF 11 N 2 195 460 UN869",
    "99",
  ].join("\n"),
};
const resolver = wasmModule.EurocontrolResolver.fromXPlane(files);

const fixes: NavpointRecord[] = resolver.fixes();
const navaids: NavpointRecord[] = resolver.navaids();
if (fixes.length !== 2 || navaids.length !== 2) {
  throw new Error(`[xplane] unexpected points: ${fixes.length} fixes, ${navaids.length} navaids`);
}
const tou = resolver.resolve_navaid("TOU") as NavpointRecord | undefined;
if (tou?.type !== "VOR" || tou.frequency !== 117.7 || tou.source !== "xplane" || tou.region !== "LF") {
  throw new Error(`[xplane] unexpected navaid TOU: ${JSON.stringify(tou)}`);
}
const dme = navaids.find((n) => n.type === "DME");
if (dme?.channel !== "124X") {
  throw new Error(`[xplane] unexpected DME TOU: ${JSON.stringify(dme)}`);
}
const un869 = resolver.resolve_airway("UN869") as AirwayRecord | undefined;
const codes = un869?.points.map((p) => p.code).join(" ");
if (codes !== "TOU FISTO NARAK") {
  throw new Error(`[xplane] unexpected airway UN869: ${codes}`);
}

// any file may be missing: the files of traffic, without header
const old = wasmModule.EurocontrolResolver.fromXPlane({ fix: " 44.29527778  001.74888889 NARAK\r\n99\r\n" });
if (old.fixes().length !== 1 || old.navaids().length !== 0 || old.airways().length !== 0) {
  throw new Error("[xplane] unexpected records of a fix file alone");
}
console.log("xplane.spec.ts passed");
