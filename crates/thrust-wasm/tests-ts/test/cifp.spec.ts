import type { ProcedureRecord } from "../../types";
import { loadWasmModule } from "./helpers";

// The procedures in ARINC 424: a few records of the CIFP of the FAA (public
// data), and a file of procedures of X-Plane (hand-written); no data needed.
const wasmModule = await loadWasmModule();

const cifp = [
  "HDR01FAACIFP18      001P013203974092612  05-NOV-202612:30:21  U.S.A. DOT FAA                                                084D6D5D",
  "SUSAEAENRT   CHATY K20    R   L N34143269W118350015                       E0115     NAR           CHATY                    311752605",
  "SUSAP KLAXK2ALAX     0     129YHN33563299W118242898E012000128         1800018000C    MNAR    LOS ANGELES INTL              360341906",
  "SUSAP KLAXK2GRW06L   0089260710 N33565680W118255218         -0001500113000055150IIUWU1                                     384281612",
  "SUSAP KLAXK2GRW06R   0108850710 N33564919W118255847         -0002500110053753150IIGPE1                                     384291804",
  "SUSAP KLAXK2DCHATY51RW06B 010         0        VA                     0710        + 00528     18000                        362741705",
  "SUSAP KLAXK2DCHATY52      010CHATYK2EA0EE      IF                                 + 05400     18000                        362771705",
  "SUSAP KLAXK2CCATLY K20    C     N33465536W118364610                       E0114     NAR           CATLY                    360632605",
  "SUSAP KLAXK2CGIGII K20    C     N33565446W118162484                       E0114     NAR           GIGII                    361132504",
  "SUSAP KLAXK2CHUNDA K20    C     N33573499W118094364                       E0113     NAR           HUNDA                    361282605",
  "SUSAP KLAXK2GRW25L   0110952510 N33561451W118225777         -0006100098000054200IILAX3                                     384341612",
  "SUSAP KLAXK2FI25L  I      010HUNDAK2PC0E  I    IF ILAXK2      07100131        PI  J 036000190018000                 0 NS   380241703",
  "SUSAP KLAXK2FI25L  I      020GIGIIK2PC0E  F    CF ILAXK2      0710007525100056PI  H 0190001900            LAX  AK2D 0 NS   380252313",
  "SUSAP KLAXK2FI25L  I      030RW25LK2PG0GY M    CF ILAXK2      0710002025100055PI    00152             -300          0 NS   380261703",
  "SUSAP KLAXK2FI25L  I      040         0  M     VR SMO K2      1600    2510    D                                     0 NS   380272102",
  "SUSAP KLAXK2FI25L  I      060CATLYK2PC0EY      CF SMO K2      1948015819470090D   + 02000                           0 NS   380292313",
].join("\n");
const faa = wasmModule.EurocontrolResolver.fromCifp(cifp);
const chaty = faa.resolve_sid("CHATY5", "KLAX", "06R") as ProcedureRecord[];
if (chaty.length !== 1 || chaty[0].runways.join("/") !== "06L/06R" || chaty[0].source !== "faa_cifp") {
  throw new Error(`[cifp] unexpected SID CHATY5: ${JSON.stringify(chaty)}`);
}
const legs = chaty[0].legs.map((l) => `${l.path_terminator} ${l.fix ?? "-"}`).join(", ");
if (legs !== "VA -, IF CHATY" || chaty[0].legs[1].altitude?.lower !== 5400) {
  throw new Error(`[cifp] unexpected legs of CHATY5: ${legs}`);
}

// the approach ILS 25L, its missed approach from the leg 040
const ils = faa.resolve_approach("I25L", "KLAX") as ProcedureRecord[];
const missed = ils[0]?.legs.map((l) => (l.missed ? 1 : 0)).join("");
if (ils.length !== 1 || ils[0].kind !== "APPROACH" || missed !== "00011") {
  throw new Error(`[cifp] unexpected approach I25L: ${JSON.stringify(ils)}`);
}

const leg = (fields: string[]): string => `SID:${[...fields, ...Array(38 - fields.length).fill(" ")].join(",")};`;
const xplane = wasmModule.EurocontrolResolver.fromXPlane({
  fix: [
    "I",
    "1101 Version - data cycle 1901, build 20181230, metadata FixXP1101.",
    "",
    " 44.295277778    1.748888889  NARAK ENRT LF 2118994",
    " 43.900000000    1.600000000  FISTO LFBO LF 2105409",
    "99",
  ].join("\n"),
  cifp: {
    LFBO: [
      leg(["010", "2", "NARA1A", "RW14B", "FISTO", "LF", "P", "C"]),
      leg(["020", "2", "NARA1A", "RW14B", "NARAK", "LF", "E", "A"]),
    ].join("\n"),
  },
});
const narak = xplane.resolve_sid("NARAK1A", "LFBO", "14L") as ProcedureRecord[];
if (narak.length !== 1 || narak[0].database_designator !== "NARA1A" || narak[0].legs[0].latitude !== 43.9) {
  throw new Error(`[cifp] unexpected SID of X-Plane: ${JSON.stringify(narak)}`);
}
console.log("cifp.spec.ts passed");
