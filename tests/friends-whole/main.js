import { tick } from "clock.js";
import Real, { Users as RealUsers } from "index.js";
export default class extends Real { async fetch(r) { await tick(this.env); return super.fetch(r); } }
export class Users extends RealUsers {
  constructor(state, env) { super(state, env); this.clocked = env; }
  async fetch(r) { await tick(this.clocked); return super.fetch(r); }
  async alarm() { await tick(this.clocked); return super.alarm(); }
}
