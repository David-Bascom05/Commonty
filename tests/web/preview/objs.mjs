// OBJ models and their materials, written for these tests.

// a square nut on a plate with a notch, whose top and bottom are one face each:
// eight corners, not convex
const NOTCHED = [[0, 0], [60, 0], [60, 40], [40, 40], [40, 15], [20, 15], [20, 40], [0, 40]];
const nut = ([x, y, z], s) => Array.from({ length: 8 }, (_, i) => `v ${x + (i & 1 ? s : 0)} ${y + (i & 2 ? s : 0)} ${z + (i & 4 ? s : 0)}`).join("\n");
export const model = ({ at = [2, 5, 6], end = "\n", tall = 6, lib = "paint.mtl" } = {}) => Buffer.from(`# written for a test
mtllib ${lib}
o plate
${[0, tall].flatMap((z) => NOTCHED.map(([x, y]) => `v ${x} ${y} ${z}`)).join("\n")}
vn 0 0 1
usemtl steel
f 8 7 6 5 4 3 2 1
usemtl top paint
f 9//1 10//1 11//1 12//1 \\
  13//1 14//1 15//1 16//1
usemtl steel
${NOTCHED.map((_, i) => `f ${i + 1} ${(i + 1) % 8 + 1} ${(i + 1) % 8 + 9} ${i + 9}`).join("\n")}
o nut
usemtl brass
${nut(at, 10)}
f -8 -6 -5 -7
f -4 -3 -1 -2
f -8 -7 -3 -4
f -6 -2 -1 -5
f -8 -4 -2 -6
f -7 -5 -1 -3
`.replaceAll("\n", end));
export const paint = (nut = "0.85 0.6 0.15") => Buffer.from(`newmtl steel\nKa 1 1 1\nKd 0.4 0.45 0.5\nmap_Kd no.png\nnewmtl top paint\n\tKd 0.1 0.35 0.75\nnewmtl brass\nKd ${nut}\nKd spectral file.rfl\n`);
