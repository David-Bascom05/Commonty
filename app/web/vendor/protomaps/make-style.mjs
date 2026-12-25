// node make-style.mjs <@protomaps/basemaps package dir> <lang> > style-<lang>.json
const [dir, lang] = process.argv.slice(2);
const { layers, namedFlavor } = await import(dir + "/dist/esm/index.js");
// the light flavour in Commonty's palette (app/web/shared/kit/kit.css)
const flavor = {
  ...namedFlavor("light"),
  background: "#EEF1F5", earth: "#F4F6F9", water: "#C9D7E6",
  park_a: "#DDEEE5", park_b: "#D3E8DC", wood_a: "#DDEEE5", wood_b: "#D3E8DC",
  boundaries: "#C4CAD2", buildings: "#E3E6E1",
  highway: "#FFFFFF", major: "#FFFFFF", highway_casing_late: "#D5D9D3", major_casing_late: "#D5D9D3",
  highway_casing_early: "#D5D9D3", major_casing_early: "#D5D9D3",
  ocean_label: "#5B635E", city_label: "#1A1F1C", state_label: "#6B736E", country_label: "#3B433E",
  roads_label_major: "#4A524D", roads_label_minor: "#6B736E", subplace_label: "#5B635E",
  pois: undefined,
};
delete flavor.pois;
const style = {
  version: 8,
  glyphs: "cmap://glyphs/{fontstack}/{range}.pbf",
  sources: {
    protomaps: {
      type: "vector",
      tiles: ["cmap://tiles/{z}/{x}/{y}"],
      maxzoom: 15,
      attribution: '<a href="https://openstreetmap.org/copyright">© OpenStreetMap</a>',
    },
  },
  // no sprite sheet: one-way arrows and road shields left out, towns by name alone
  layers: layers("protomaps", flavor, { lang })
    .filter((l) => l.id !== "roads_oneway" && l.id !== "roads_shields")
    .map((l) => {
      if (!l.layout) return l;
      const layout = Object.fromEntries(Object.entries(l.layout).filter(([k]) => !k.startsWith("icon-")));
      return { ...l, layout };
    }),
};
process.stdout.write(JSON.stringify(style));
