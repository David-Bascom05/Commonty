// the made-up clock: the same file the devices and the boxes read, before each request
const Real = Date;
let ahead = 0;
globalThis.Date = class Date extends Real {
  constructor(...a) { a.length ? super(...a) : super(Real.now() + ahead * 1000); }
  static now() { return Real.now() + ahead * 1000; }
};
export const tick = async (env) => { ahead = Number((await (await env.CLOCK.fetch("http://clock/" + env.CLOCK_FILE)).text()).trim()); };
