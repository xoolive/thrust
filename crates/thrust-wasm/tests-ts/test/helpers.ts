import { mkdirSync, readFileSync, writeFileSync, existsSync, readdirSync, statSync } from "node:fs";
import { zstdDecompressSync } from "node:zlib";
import { basename, dirname, join, resolve } from "node:path";
import { homedir } from "node:os";
import { fileURLToPath, pathToFileURL } from "node:url";

if ((process.env.http_proxy || process.env.HTTP_PROXY) && !process.env.NODE_USE_ENV_PROXY) {
  process.env.NODE_USE_ENV_PROXY = "1";
}

const here = dirname(fileURLToPath(import.meta.url));
const pkgRoot = resolve(here, "../../pkg");
const workspaceRoot = resolve(here, "../../../..");

function loadDotEnvFile(): void {
  const envPath = resolve(workspaceRoot, ".env");
  if (!existsSync(envPath)) {
    return;
  }
  const raw = readFileSync(envPath, "utf-8");
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) {
      continue;
    }
    const eq = trimmed.indexOf("=");
    if (eq <= 0) {
      continue;
    }
    const key = trimmed.slice(0, eq).trim();
    const value = trimmed.slice(eq + 1).trim();
    if (!process.env[key]) {
      process.env[key] = value;
    }
  }
}

loadDotEnvFile();

const expandHome = (path: string): string => (path.startsWith("~/") ? join(homedir(), path.slice(2)) : path);

// The real data sets, in the folder AIRAC_DATA (one sub-folder per source:
// faa_arcgis/, faa_nasr/, eurocontrol_aixm/AIRAC_XXXX/, eurocontrol_ddr/),
// from the environment or the .env file of the workspace. With
// AIRAC_TEST_DOWNLOAD=1, the FAA data missing are downloaded there.
function airacData(source: string): string {
  const root = process.env.AIRAC_DATA;
  if (!root) {
    throw new Error("AIRAC_DATA must be set (the folder of the AIRAC data sets)");
  }
  // the AIXM data of France and China, now under other_aixm, else under
  // their former names
  const moved: Record<string, string> = { sia_france: "other_aixm/france", eaipchina: "other_aixm/china" };
  const path = moved[source] ? join(expandHome(root), moved[source]) : undefined;
  return path && existsSync(path) ? path : join(expandHome(root), source);
}

const downloadAllowed = (): boolean => process.env.AIRAC_TEST_DOWNLOAD === "1";

/** The EUROCONTROL data tested, in AIRAC_DATA. */
const EUROCONTROL_AIXM = "eurocontrol_aixm/AIRAC_2413";
const EUROCONTROL_DDR = "eurocontrol_ddr/ENV_PostOPS_AIRAC_2111_04NOV2021_With_Airspace_Closure.zip";
/** The NASR cycle downloaded when none is there (AIRAC_TEST_DOWNLOAD=1). */
const NASR_AIRAC = "2508";

const ARCGIS_BASE = "https://opendata.arcgis.com/datasets";
const ARCGIS_DATASETS: Record<string, string> = {
  "faa_airports.json": "e747ab91a11045e8b3f8a3efd093d3b5_0",
  "faa_ats_routes.json": "acf64966af5f48a1a40fdbcb31238ba7_0",
  "faa_designated_points.json": "861043a88ff4486c97c3789e7dcdccc6_0",
  "faa_navaid_components.json": "c9254c171b6741d3a5e494860761443a_0",
};

let wasmModulePromise: Promise<any> | null = null;

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, ms);
  });
}

async function requestWithRetry(url: string, init?: RequestInit, attempts = 3): Promise<Response> {
  let lastError: unknown = null;
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    try {
      const response = await fetch(url, init);
      if (response.status === 429 || response.status >= 500) {
        if (attempt + 1 < attempts) {
          await sleep(500 * (attempt + 1));
          continue;
        }
      }
      return response;
    } catch (error) {
      lastError = error;
      if (attempt + 1 < attempts) {
        await sleep(500 * (attempt + 1));
        continue;
      }
    }
  }

  throw lastError instanceof Error ? lastError : new Error(`Failed to fetch ${url}`);
}

async function fetchBytes(url: string): Promise<Uint8Array> {
  const response = await requestWithRetry(url, { redirect: "follow" });
  if (!response.ok) {
    throw new Error(`Failed to fetch ${url}: ${response.status} ${response.statusText}`);
  }
  return new Uint8Array(await response.arrayBuffer());
}

export async function ensureArcgisCacheFile(filename: string): Promise<string> {
  const arcgisDir = airacData("faa_arcgis");
  const filePath = join(arcgisDir, filename);
  // the GeoJSON file, or the same compressed with Zstandard (see readJson)
  for (const path of [`${filePath}.zst`, filePath]) {
    if (existsSync(path) && statSync(path).size > 0) {
      return path;
    }
  }
  if (!downloadAllowed()) {
    throw new Error(`${filePath} is missing (set AIRAC_TEST_DOWNLOAD=1 to download it)`);
  }

  const datasetId = ARCGIS_DATASETS[filename];
  if (!datasetId) {
    throw new Error(`Unknown ArcGIS dataset: ${filename}`);
  }

  mkdirSync(arcgisDir, { recursive: true });
  const url = `${ARCGIS_BASE}/${datasetId}.geojson`;
  const body = await fetchBytes(url);
  writeFileSync(filePath, body);
  return filePath;
}

function effectiveDateFromAiracCode(code: string): string {
  if (!/^\d{4}$/.test(code)) {
    throw new Error(`invalid AIRAC code ${code}`);
  }
  const yy = Number(code.slice(0, 2));
  const cycle = Number(code.slice(2, 4));
  if (cycle < 1 || cycle > 14) {
    throw new Error(`invalid AIRAC cycle ${code}`);
  }

  const epoch = Date.UTC(1998, 0, 29);
  const msPerDay = 24 * 3600 * 1000;
  const year = 2000 + yy;
  const jan1 = Date.UTC(year, 0, 1);
  const extraDays = ((((jan1 - epoch) / msPerDay) % 28) + 28) % 28;
  const yearEpoch = jan1 - (extraDays - 28) * msPerDay;
  const effective = new Date(yearEpoch + (cycle - 1) * 28 * msPerDay);
  const yyyy = effective.getUTCFullYear();
  const mm = `${effective.getUTCMonth() + 1}`.padStart(2, "0");
  const dd = `${effective.getUTCDate()}`.padStart(2, "0");
  return `${yyyy}-${mm}-${dd}`;
}

/** The latest NASR subscription file in AIRAC_DATA/faa_nasr. */
export async function ensureNasrZipPath(): Promise<string> {
  const nasrDir = airacData("faa_nasr");
  if (existsSync(nasrDir)) {
    const names = readdirSync(nasrDir)
      .filter((name) => name.startsWith("28DaySubscription_Effective_") && name.endsWith(".zip"))
      .sort();
    for (let i = names.length - 1; i >= 0; i -= 1) {
      const candidate = join(nasrDir, names[i]);
      if (statSync(candidate).size > 0) {
        return candidate;
      }
    }
  }
  if (!downloadAllowed()) {
    throw new Error(`No NASR file in ${nasrDir} (set AIRAC_TEST_DOWNLOAD=1 to download one)`);
  }

  mkdirSync(nasrDir, { recursive: true });
  const name = `28DaySubscription_Effective_${effectiveDateFromAiracCode(NASR_AIRAC)}.zip`;
  const body = await fetchBytes(`https://nfdc.faa.gov/webContent/28DaySub/${name}`);
  const namedPath = join(nasrDir, name);
  writeFileSync(namedPath, body);
  return namedPath;
}

/** A JSON file, compressed with Zstandard if its name ends with `.zst`. */
export function readJson(path: string): any {
  const bytes = readFileSync(path);
  const text = path.endsWith(".zst") ? zstdDecompressSync(bytes) : bytes;
  return JSON.parse(text.toString("utf-8"));
}

export function readBytes(path: string): Uint8Array {
  return new Uint8Array(readFileSync(path));
}

export async function loadWasmModule(): Promise<any> {
  if (!wasmModulePromise) {
    wasmModulePromise = (async () => {
      const wasmModule = await import(pathToFileURL(resolve(pkgRoot, "thrust_wasm.js")).toString());
      if (typeof wasmModule.default === "function") {
        const wasmBytes = readFileSync(resolve(pkgRoot, "thrust_wasm_bg.wasm"));
        await wasmModule.default({ module_or_path: wasmBytes });
      }
      return wasmModule;
    })();
  }
  return wasmModulePromise;
}

function firstMatchingFile(dir: string, predicate: (name: string) => boolean): string | null {
  const names = readdirSync(dir);
  for (const name of names) {
    if (predicate(name)) {
      return join(dir, name);
    }
  }
  return null;
}

export type EurocontrolInputs = {
  aixmFolder: Record<string, Uint8Array>;
  ddrFolder?: Record<string, string>;
  ddrArchive?: Uint8Array;
};

export function loadEurocontrolInputs(): EurocontrolInputs | null {
  const aixmRoot = airacData(EUROCONTROL_AIXM);
  const ddrRoot = airacData(EUROCONTROL_DDR);
  if (!existsSync(aixmRoot) || !existsSync(ddrRoot)) {
    return null;
  }

  const airportZipPath = join(aixmRoot, "AirportHeliport.BASELINE.zip");
  const designatedZipPath = join(aixmRoot, "DesignatedPoint.BASELINE.zip");
  const navaidZipPath = join(aixmRoot, "Navaid.BASELINE.zip");
  const routeZipPath = join(aixmRoot, "Route.BASELINE.zip");
  const routeSegmentZipPath = join(aixmRoot, "RouteSegment.BASELINE.zip");
  const arrivalLegZipPath = join(aixmRoot, "ArrivalLeg.BASELINE.zip");
  const departureLegZipPath = join(aixmRoot, "DepartureLeg.BASELINE.zip");
  const siaZipPath = join(aixmRoot, "StandardInstrumentArrival.BASELINE.zip");
  const sidZipPath = join(aixmRoot, "StandardInstrumentDeparture.BASELINE.zip");
  const airspaceZipPath = join(aixmRoot, "Airspace.BASELINE.zip");
  if (
    !existsSync(airportZipPath) ||
    !existsSync(designatedZipPath) ||
    !existsSync(navaidZipPath) ||
    !existsSync(routeZipPath) ||
    !existsSync(routeSegmentZipPath) ||
    !existsSync(arrivalLegZipPath) ||
    !existsSync(departureLegZipPath) ||
    !existsSync(siaZipPath) ||
    !existsSync(sidZipPath) ||
    !existsSync(airspaceZipPath)
  ) {
    return null;
  }

  let ddrFolder: Record<string, string> | undefined;
  let ddrArchive: Uint8Array | undefined;

  const ddrStats = statSync(ddrRoot);
  if (ddrStats.isFile()) {
    ddrArchive = new Uint8Array(readFileSync(ddrRoot));
  } else {
    const navpointsPath = firstMatchingFile(ddrRoot, (name) => name.startsWith("AIRAC_") && name.endsWith(".nnpt"));
    const routesPath = firstMatchingFile(ddrRoot, (name) => name.startsWith("AIRAC_") && name.endsWith(".routes"));
    const airportsPath = firstMatchingFile(ddrRoot, (name) => name.startsWith("VST_") && name.endsWith("_Airports.arp"));
    const sectorsArePath = firstMatchingFile(ddrRoot, (name) => name.startsWith("Sectors_") && name.endsWith(".are"));
    const sectorsSlsPath = firstMatchingFile(ddrRoot, (name) => name.startsWith("Sectors_") && name.endsWith(".sls"));
    const freeRouteArePath = firstMatchingFile(ddrRoot, (name) => name.startsWith("Free_Route_") && name.endsWith(".are"));
    const freeRouteSlsPath = firstMatchingFile(ddrRoot, (name) => name.startsWith("Free_Route_") && name.endsWith(".sls"));
    const freeRouteFrpPath = firstMatchingFile(ddrRoot, (name) => name.startsWith("Free_Route_") && name.endsWith(".frp"));
    if (
      !navpointsPath ||
      !routesPath ||
      !airportsPath ||
      !sectorsArePath ||
      !sectorsSlsPath ||
      !freeRouteArePath ||
      !freeRouteSlsPath ||
      !freeRouteFrpPath
    ) {
      return null;
    }
    ddrFolder = {
      "navpoints.nnpt": readFileSync(navpointsPath, "utf-8"),
      "routes.routes": readFileSync(routesPath, "utf-8"),
      "airports.arp": readFileSync(airportsPath, "utf-8"),
      "sectors.are": readFileSync(sectorsArePath, "utf-8"),
      "sectors.sls": readFileSync(sectorsSlsPath, "utf-8"),
      "free_route.are": readFileSync(freeRouteArePath, "utf-8"),
      "free_route.sls": readFileSync(freeRouteSlsPath, "utf-8"),
      "free_route.frp": readFileSync(freeRouteFrpPath, "utf-8"),
    };
  }

  return {
    aixmFolder: {
      "AirportHeliport.BASELINE.zip": new Uint8Array(readFileSync(airportZipPath)),
      "DesignatedPoint.BASELINE.zip": new Uint8Array(readFileSync(designatedZipPath)),
      "Navaid.BASELINE.zip": new Uint8Array(readFileSync(navaidZipPath)),
      "Route.BASELINE.zip": new Uint8Array(readFileSync(routeZipPath)),
      "RouteSegment.BASELINE.zip": new Uint8Array(readFileSync(routeSegmentZipPath)),
      "ArrivalLeg.BASELINE.zip": new Uint8Array(readFileSync(arrivalLegZipPath)),
      "DepartureLeg.BASELINE.zip": new Uint8Array(readFileSync(departureLegZipPath)),
      "StandardInstrumentArrival.BASELINE.zip": new Uint8Array(readFileSync(siaZipPath)),
      "StandardInstrumentDeparture.BASELINE.zip": new Uint8Array(readFileSync(sidZipPath)),
      "Airspace.BASELINE.zip": new Uint8Array(readFileSync(airspaceZipPath)),
    },
    ddrFolder,
    ddrArchive,
  };
}

/**
 * The latest export of the SIA (France) in AIRAC_DATA/sia_france
 * (`export_xml_bd_sia_*.zip`, in it or in a sub-folder), or null.
 */
export function findSiaFranceExport(): string | null {
  if (!process.env.AIRAC_DATA) {
    return null;
  }
  const root = airacData("sia_france");
  if (!existsSync(root)) {
    return null;
  }
  const isExport = (name: string): boolean => name.startsWith("export_xml_bd_sia_") && name.endsWith(".zip");
  const found: string[] = [];
  for (const name of readdirSync(root)) {
    const path = join(root, name);
    if (statSync(path).isDirectory()) {
      found.push(...readdirSync(path).filter(isExport).map((n) => join(path, n)));
    } else if (isExport(name)) {
      found.push(path);
    }
  }
  // export_xml_bd_sia_2026-11-26-v03.zip: by date, then version
  const key = (path: string): string => basename(path);
  found.sort((a, b) => key(a).localeCompare(key(b)));
  return found.length > 0 ? found[found.length - 1] : null;
}

/**
 * The latest cycle of the AIXM data set of a country in
 * AIRAC_DATA/open_aixm (`<country>/AIRAC_<cycle>/`), as file name to
 * content, or null.
 */
export function loadOpenAixm(country: string): Record<string, Uint8Array> | null {
  if (!process.env.AIRAC_DATA) {
    return null;
  }
  const root = join(airacData("open_aixm"), country);
  if (!existsSync(root)) {
    return null;
  }
  const cycles = readdirSync(root)
    .filter((n) => /^AIRAC_\d{4}$/.test(n))
    .sort();
  if (cycles.length === 0) {
    return null;
  }
  const folder = join(root, cycles[cycles.length - 1]);
  const files: Record<string, Uint8Array> = {};
  for (const name of readdirSync(folder).filter((n) => n.endsWith(".BASELINE.zip"))) {
    files[name] = readBytes(join(folder, name));
  }
  return files;
}
