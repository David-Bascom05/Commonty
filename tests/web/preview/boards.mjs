// A board's copper as Gerber, its holes as Excellon and a drawing as DXF, all
// written for these tests.
const c = (v) => String(Math.round(v * 1e6));
export const at = (x, y, d) => `X${c(x)}Y${c(y)}D0${d}*`;
export const HEAD = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n";
export const gbr = (body, head = HEAD) => Buffer.from(`${head}${body}\nM02*\n`);

// copper with a window in it, a chip's pads, a ring of four spokes, a circle
export function copper(more = at(24, 14, 3)) {
  const row = (x) => Array.from({ length: 8 }, (_, i) => at(x, 6 + i * 1.27, 3));
  return gbr(["%AMTHERM*7,0,0,2.4,1.6,0.4,45*%", "%ADD10C,0.3*%", "%ADD11R,1.6X0.6*%", "%ADD12O,2X1.2X0.6*%", "%ADD14THERM*%", "%ADD16C,2.6*%",
    "G36*", at(1, 1, 2), "G01*", at(59, 1, 1), at(59, 29, 1), at(1, 29, 1), at(1, 1, 1), "G37*",
    "%LPC*%", "G36*", at(3, 3, 2), at(40, 3, 1), at(40, 27, 1), at(3, 27, 1), at(3, 3, 1), "G37*", "D16*", at(50, 8, 3), "%LPD*%", "D14*", at(50, 8, 3),
    "D11*", ...row(8), ...row(16), "D12*", at(24, 6, 3), more, "D10*", at(16, 6, 2), at(20, 6, 1), at(20, 20, 1),
    "G75*", at(35, 20, 2), "G03*", `X${c(35)}Y${c(20)}I${c(-4)}J0D01*`].join("\n"));
}
export const holes = () => Buffer.from(`M48
; DRILL file
METRIC
T1C0.600
T2C1.000
T3C3.200
%
G90
G05
T1
X24.0Y6.0
X24.0Y14.0
T2
X24.0Y18.0G85X27.0Y18.0
T3
X4.0Y4.0
X56.0Y26.0
M30
`);

// pairs of a number and a value, one on a line each
export const pairs = (...v) => `${v.join("\n")}\n`;
export const drawing = ({ head = pairs(9, "$INSUNITS", 70, 4), tables = "", blocks = "", items = "" }) => Buffer.from(
  `${pairs(0, "SECTION", 2, "HEADER")}${head}${pairs(0, "ENDSEC", 0, "SECTION", 2, "TABLES")}${tables}${pairs(0, "ENDSEC", 0, "SECTION", 2, "BLOCKS")}${blocks}${pairs(0, "ENDSEC", 0, "SECTION", 2, "ENTITIES")}${items}${pairs(0, "ENDSEC", 0, "EOF")}`);
export const layer = (name, colour, type = "CONTINUOUS", flags = 0) => pairs(0, "LAYER", 2, name, 70, flags, 62, colour, 6, type);

// a plate with four bolts, a hatched ring, centre lines and what is written on it
export function plate(more = "") {
  const bend = Math.tan(Math.PI / 8), bolt = Array.from({ length: 6 }, (_, i) => pairs(10, 5 * Math.cos((i * Math.PI) / 3), 20, 5 * Math.sin((i * Math.PI) / 3))).join("");
  const ring = (x0, x1) => pairs(92, 2, 72, 1, 73, 1, 93, 2, 10, x0, 20, 30, 42, 1, 10, x1, 20, 30, 42, 1, 97, 0);
  return drawing({
    tables: pairs(0, "TABLE", 2, "LTYPE", 0, "LTYPE", 2, "CENTER", 49, 8, 49, -2, 49, 2, 49, -2, 0, "ENDTAB", 0, "TABLE", 2, "LAYER") + layer("OUTLINE", 7) + layer("CENTRE", 1, "CENTER") + layer("HATCH", 8) + layer("NOTES", 2) + layer("HIDDEN", -5) + pairs(0, "ENDTAB"),
    blocks: pairs(0, "BLOCK", 8, 0, 2, "BOLT", 10, 0, 20, 0, 0, "CIRCLE", 8, 0, 10, 0, 20, 0, 40, 3, 0, "LWPOLYLINE", 8, 0, 62, 0, 90, 6, 70, 1) + bolt + pairs(0, "ENDBLK"),
    items: pairs(0, "LWPOLYLINE", 8, "OUTLINE", 90, 8, 70, 1) + [[8, 0, 0], [92, 0, bend], [100, 8, 0], [100, 52, bend], [92, 60, 0], [8, 60, bend], [0, 52, 0], [0, 8, bend]].map(([x, y, b]) => pairs(10, x, 20, y, 42, b)).join("")
      + [[12, 12, 1], [88, 12, 4], [88, 48, 6], [12, 48, 30]].map(([x, y, n], i) => pairs(0, "INSERT", 8, "OUTLINE", 62, n, 2, "BOLT", 10, x, 20, y, 50, i * 15)).join("")
      + pairs(0, "LINE", 8, "CENTRE", 10, -5, 20, 30, 11, 105, 21, 30, 0, "CIRCLE", 8, "OUTLINE", 10, 50, 20, 30, 40, 15)
      + pairs(0, "HATCH", 8, "HATCH", 10, 0, 20, 0, 70, 0, 91, 2) + ring(35, 65) + ring(42, 58) + pairs(75, 0, 78, 1, 53, 45, 43, 0, 44, 0, 45, -1.4142, 46, 1.4142, 79, 0)
      + pairs(0, "TEXT", 8, "NOTES", 10, 0, 20, 66, 40, 4, 1, "PLATE %%c30", 0, "MTEXT", 8, "NOTES", 10, 60, 20, 78, 40, 2.5, 41, 45, 71, 1, 1, "{\\fArial|b0;All corners R8.}\\PRemove burrs")
      + pairs(0, "LINE", 8, "HIDDEN", 10, 0, 20, 0, 11, 100, 21, 60, 0, "LINE", 8, 0, 67, 1, 10, 0, 20, 0, 11, 1000, 21, 1000) + more,
  });
}
