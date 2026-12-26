import { basename } from "node:path";

import type { AirspaceCompositeRecord, AirportRecord, AirwayRecord, NavpointRecord } from "../../types";
import { findSiaFranceExport, loadWasmModule, readBytes } from "./helpers";

// An export of the SIA (France) loads all its tables: airports, points,
// routes and airspaces. Skipped without an export in AIRAC_DATA/sia_france.
const exportPath = findSiaFranceExport();
if (!exportPath) {
  console.log("sia_france.spec.ts skipped: no export_xml_bd_sia_*.zip in AIRAC_DATA/sia_france");
} else {
  const wasmModule = await loadWasmModule();
  const resolver = wasmModule.EurocontrolResolver.fromSiaFrance(basename(exportPath), readBytes(exportPath));

  const airports: AirportRecord[] = resolver.airports();
  const fixes: NavpointRecord[] = resolver.fixes();
  const airways: AirwayRecord[] = resolver.airways();
  const airspaces: AirspaceCompositeRecord[] = resolver.airspaces();
  for (const [table, count] of [
    ["airports", airports.length],
    ["points", fixes.length],
    ["routes", airways.length],
    ["airspaces", airspaces.length],
  ] as const) {
    if (count < 100) {
      throw new Error(`[sia_france] too few ${table}: ${count}`);
    }
  }
  if (!airports.every((a) => a.source === "sia_france")) {
    throw new Error("[sia_france] airports of another source");
  }

  const lfbo = resolver.resolve_airport("LFBO") as AirportRecord | undefined;
  if (lfbo?.iata !== "TLS" || Math.abs(lfbo.latitude - 43.635) > 0.01) {
    throw new Error(`[sia_france] unexpected LFBO: ${JSON.stringify(lfbo)}`);
  }
  const tou = resolver.resolve_navaid("TOU") as NavpointRecord | undefined;
  if (tou?.kind !== "navaid" || !tou.point_type?.includes("VOR")) {
    throw new Error(`[sia_france] unexpected navaid TOU: ${JSON.stringify(tou)}`);
  }
  if (tou.type !== "VOR/DME" || tou.channel === undefined || tou.frequency === undefined) {
    throw new Error(`[sia_france] TOU without type, channel or frequency: ${JSON.stringify(tou)}`);
  }
  // a DME alone: its channel, and the frequency paired with it
  const cgn = (resolver.navaids() as NavpointRecord[]).find((n) => n.code === "CGN" && n.type === "DME");
  if (cgn?.channel !== "82Y" || Math.abs((cgn.frequency ?? 0) - 113.55) > 1e-6) {
    throw new Error(`[sia_france] unexpected DME CGN: ${JSON.stringify(cgn)}`);
  }
  const fisto = resolver.resolve_fix("FISTO") as NavpointRecord | undefined;
  if (fisto?.kind !== "fix") {
    throw new Error(`[sia_france] unexpected fix FISTO: ${JSON.stringify(fisto)}`);
  }

  const a25 = resolver.resolve_airway("A25") as AirwayRecord | undefined;
  const a25Points = a25?.points.map((p) => p.code) ?? [];
  if (a25Points.length < 10 || !a25Points.includes("NTS") || !a25Points.includes("REN")) {
    throw new Error(`[sia_france] unexpected route A25: ${a25Points.join(" ")}`);
  }

  const tma = resolver.resolve_airspace("LFBO") as AirspaceCompositeRecord | undefined;
  if (!tma || tma.layers.length < 2 || !tma.layers.every((l) => l.coordinates.length > 2)) {
    throw new Error(`[sia_france] unexpected airspace LFBO: ${tma?.layers.length} layers`);
  }
  // the airspaces defined by a point only: their point, no coordinates
  const pointOnly = airspaces.flatMap((a) => a.layers).filter((l) => l.coordinates.length === 0);
  if (pointOnly.length === 0 || !pointOnly.every((l) => l.point !== undefined)) {
    throw new Error(`[sia_france] airspaces defined by a point without their point`);
  }

  const segments = resolver.enrichRoute("LFBO FISTO DCT TOU") as unknown[];
  if (segments.length !== 2) {
    throw new Error(`[sia_france] unexpected route LFBO FISTO DCT TOU: ${segments.length} segments`);
  }
  console.log("sia_france.spec.ts passed");
}
