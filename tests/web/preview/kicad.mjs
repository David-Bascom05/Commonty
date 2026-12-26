// KiCad files made up for the viewers' tests: a sheet, a board, a library and
// a footprint of our own, holding one of each thing that is drawn.
const F = "(effects (font (size 1.27 1.27)))";
const left = "(effects (font (size 1.27 1.27)) (justify left))";
export const id = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
const pin = (kind, x, y, turn, name, number) => `(pin input ${kind} (at ${x} ${y} ${turn}) (length 5.08) (name "${name}" ${F}) (number "${number}" ${F}))`;
export const CHIP = (name = "T:CHIP") => `(symbol "${name}" (pin_names (offset 1.016)) (property "Reference" "U" (at 0 11.43 0) ${F}) (property "Value" "CHIP" (at 0 13 0) ${F})
 (symbol "CHIP_1_1" (rectangle (start -7.62 10.16) (end 7.62 -10.16) (stroke (width 0.254) (type default)) (fill (type background)))
  (circle (center 0 0) (radius 2) (stroke (width 0) (type default)) (fill (type outline))) (arc (start -3 -5) (mid 0 -7) (end 3 -5) (stroke (width 0.2) (type default)) (fill (type none)))
  ${pin("line", -12.7, 7.62, 0, "IN", 1)} ${pin("inverted", -12.7, 0, 0, "~{RESET}", 2)} ${pin("clock", -12.7, -7.62, 0, "CLK", 3)} ${pin("line", 12.7, 7.62, 180, "OUT", 4)} ${pin("line", 0, 15.24, 270, "VCC", 5)} ${pin("line", 0, -15.24, 90, "GND", 6)}))`;
export const placed = (n, x, y, turn, ref, { mirror = "", value = "CHIP", lib = "T:CHIP" } = {}) => `(symbol (lib_id "${lib}") (at ${x} ${y} ${turn}) ${mirror && `(mirror ${mirror})`} (unit 1) (uuid "${id(n)}")
 (property "Reference" "${ref}" (at ${x + 9} ${y - 12} ${turn}) ${left}) (property "Value" "${value}" (at ${x + 9} ${y - 9} ${turn}) ${left}))`;
export const sheet = (more = "", libs = CHIP()) => Buffer.from(`(kicad_sch (version 20250114) (generator "commonty_test") (uuid "${id(1)}") (paper "A4")
(title_block (title "Lamp driver") (date "2026-12-25") (rev "B") (company "Garden shed")) (lib_symbols ${libs})
(junction (at 60 60) (diameter 0) (color 0 0 0 0) (uuid "${id(2)}")) (no_connect (at 112.7 92.38) (uuid "${id(3)}"))
(wire (pts (xy 40 60) (xy 80 60)) (stroke (width 0) (type default)) (uuid "${id(4)}")) (bus (pts (xy 40 70) (xy 80 70)) (stroke (width 0) (type default)) (uuid "${id(5)}"))
(text "A note on the page" (at 40 85 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid "${id(8)}")) (label "NET_A" (at 44 60 0) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid "${id(9)}"))
(global_label "GLOB" (shape input) (at 80 60 0) ${left} (uuid "${id(10)}")) (hierarchical_label "HIER" (shape output) (at 40 60 180) (effects (font (size 1.27 1.27)) (justify right)) (uuid "${id(11)}"))
${placed(20, 100, 100, 0, "U1")} ${placed(21, 150, 100, 90, "U2")} ${placed(22, 200, 100, 0, "U3", { mirror: "y" })}
(sheet (at 200 40) (size 30 20) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0)) (uuid "${id(30)}") (property "Sheetname" "power" (at 200 39.2 0) ${left}) (property "Sheetfile" "sub/power.kicad_sch" (at 200 60.6 0) ${left}) (pin "EN" input (at 200 50 180) ${left}))
${more} (sheet_instances (path "/" (page "1"))))`);
export const library = (...symbols) => Buffer.from(`(kicad_symbol_lib (version 20241209) (generator "commonty_test") ${symbols.join("\n")})`);

const LAYERS = `(layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal "Under") (1 "F.Mask" user) (3 "B.Mask" user) (5 "F.SilkS" user) (7 "B.SilkS" user) (25 "Edge.Cuts" user) (31 "F.CrtYd" user) (35 "F.Fab" user))`;
const words = (size, more = "") => `(effects (font (size ${size} ${size}) (thickness 0.15)) ${more})`;
export const part = (x, y, turn, ref = "R1") => `(footprint "T:R" (layer "F.Cu") (uuid "${id(100 + x)}") (at ${x} ${y} ${turn}) (property "Reference" "${ref}" (at 0 -2 ${turn}) (layer "F.SilkS") ${words(1)})
 (fp_line (start -2 -1.2) (end 2 -1.2) (stroke (width 0.12) (type solid)) (layer "F.SilkS")) (fp_rect (start -2.2 -1.4) (end 2.2 1.4) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
 (pad "1" smd roundrect (at -1.5 0 ${turn}) (size 1 1.6) (layers "F.Cu" "F.Mask") (roundrect_rratio 0.25) (net 1 "GND")) (pad "2" thru_hole oval (at 1.5 0 ${turn}) (size 1.2 2) (drill oval 0.6 1.2) (layers "*.Cu" "*.Mask") (net 2 "/power/VCC")))`;
export const board = (more = "", parts = part(20, 20, 0) + part(30, 25, 90, "R2")) => Buffer.from(`(kicad_pcb (version 20241229) (generator "commonty_test") (general (thickness 1.6)) (paper "A4") ${LAYERS} (setup (pad_to_mask_clearance 0.05)) (net 0 "") (net 1 "GND") (net 2 "/power/VCC")
${parts} (gr_rect (start 10 10) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) (gr_text "Lamp" (at 40 35 0) (layer "F.SilkS") ${words(2)}) (gr_text "under" (at 40 30 0) (layer "B.SilkS") ${words(1.5, "(justify mirror)")})
(segment (start 18.5 20) (end 18.5 32) (width 0.3) (layer "F.Cu") (net 1)) (segment (start 18.5 32) (end 40 32) (width 0.3) (layer "B.Cu") (net 1)) (arc (start 40 32) (mid 43 29) (end 40 26) (width 0.3) (layer "B.Cu") (net 1)) (via (at 18.5 32) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
(zone (net 1) (net_name "GND") (layer "In1.Cu") (hatch edge 0.5) (min_thickness 0.25) (polygon (pts (xy 11 11) (xy 49 11) (xy 49 39) (xy 11 39))) (filled_polygon (layer "In1.Cu") (pts (xy 11 11) (xy 49 11) (xy 49 39) (xy 11 39)))) ${more})`);
export const footprint = () => Buffer.from(part(0, 0, 0, "REF**").replace(/\(at 0 0 0\)/, ""));
