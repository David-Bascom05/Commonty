// A board's copper as Gerber and its holes as Excellon, written for these tests.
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
