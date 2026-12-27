import type { AirportRecord, NavpointRecord } from "../../types";
import { loadOpenAixm, loadWasmModule } from "./helpers";

// The AIXM data set of the United Kingdom, read as those of EUROCONTROL,
// of source open_aixm. Skipped without AIRAC_DATA/open_aixm/uk.
const files = loadOpenAixm("uk");
if (!files) {
  console.log("open_aixm.spec.ts skipped: no AIRAC_DATA/open_aixm/uk/AIRAC_*");
} else {
  const wasmModule = await loadWasmModule();
  const resolver = wasmModule.EurocontrolResolver.fromOpenAixm(files);

  const airports: AirportRecord[] = resolver.airports();
  if (airports.length < 50 || !airports.every((a) => a.source === "open_aixm")) {
    throw new Error(`[open_aixm] unexpected airports: ${airports.length}`);
  }
  const egll = resolver.resolve_airport("EGLL") as AirportRecord | undefined;
  if (!egll || Math.abs(egll.latitude - 51.47) > 0.05) {
    throw new Error(`[open_aixm] unexpected EGLL: ${JSON.stringify(egll)}`);
  }
  // Biggin Hill VOR/DME
  const big = resolver.resolve_navaid("BIG") as NavpointRecord | undefined;
  if (!big || Math.abs(big.latitude - 51.33) > 0.1 || big.source !== "open_aixm") {
    throw new Error(`[open_aixm] unexpected BIG: ${JSON.stringify(big)}`);
  }
  console.log("open_aixm.spec.ts passed");
}
