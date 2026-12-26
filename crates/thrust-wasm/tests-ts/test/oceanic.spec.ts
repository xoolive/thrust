import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import type { OceanicTrack } from "../../types";
import { loadWasmModule } from "./helpers";

const wasmModule = await loadWasmModule();

const natPath = fileURLToPath(new URL("../../../../python/tests/data/faa_nat.json", import.meta.url));
const tracks: OceanicTrack[] = wasmModule.parseFaaNat(readFileSync(natPath, "utf-8"));
if (tracks.map((t) => t.ident).join("") !== "VWXYZABCDEF") {
  throw new Error(`Unexpected NAT tracks: ${tracks.map((t) => t.ident).join("")}`);
}
const x = tracks[2];
if (x.source !== "CZQX" || x.valid_from !== "2026-12-17T01:00:00Z" || x.points[1].latitude !== 52.5) {
  throw new Error(`Unexpected NAT track X: ${JSON.stringify(x)}`);
}

// the text page, the fallback of the feed: no track in an empty page
const fromText: OceanicTrack[] = wasmModule.parseFaaNatText("<html><pre></pre></html>", 2026);
if (fromText.length !== 0) {
  throw new Error(`Unexpected NAT tracks of an empty page: ${fromText.length}`);
}

// named points placed with the navigation points of a resolver
const designatedPoints = {
  type: "FeatureCollection",
  features: [
    { type: "Feature", properties: { IDENT: "NEEKO", LATITUDE: "52-24-00.000N", LONGITUDE: "055-50-00.000W" } },
    { type: "Feature", properties: { IDENT: "RESNO", LATITUDE: "55-00-00.000N", LONGITUDE: "015-00-00.000W" } },
  ],
};
const resolver = new wasmModule.FaaArcgisResolver([designatedPoints]);
const resolved: OceanicTrack[] = resolver.resolveTracks(tracks);
const v = resolved[0];
if (v.points[0].latitude !== 52.4 || v.points[5].longitude !== -15 || v.points[6].latitude !== undefined) {
  throw new Error(`Unexpected resolved NAT track V: ${JSON.stringify(v.points)}`);
}
console.log("oceanic.spec.ts passed");
