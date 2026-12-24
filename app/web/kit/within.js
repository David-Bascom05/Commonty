// What `p` answers, or an error once `ms` have passed: its answer after that
// goes nowhere
"use strict";

export function within(p, ms, why = "no answer in time") {
  let timer;
  return Promise.race([p, new Promise((_, no) => { timer = setTimeout(() => no(new Error(why)), ms); })]).finally(() => clearTimeout(timer));
}
